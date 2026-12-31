//! Manifest interpretation: TOML parsing, Signals, and Workspace Scope.

use std::fs;
use std::path::{Component, Path, PathBuf};

use glob::{MatchOptions, Pattern};
use toml::{Table, Value};

use super::signals::{Signal, SignalSet};

/// Glob options for `[workspace] members`, as Cargo expands them.
///
/// Cargo matches one directory level per pattern segment, so `*` and `?`
/// never match a `/`. The repository walk still skips dot-directories, so it
/// never scans a `.hidden` crate even though `require_literal_leading_dot:
/// false` lets `*` match its name.
const MEMBER_GLOB: MatchOptions = MatchOptions {
    case_sensitive: true,
    require_literal_separator: true,
    require_literal_leading_dot: false,
};

/// Manifest tables whose entries are dependencies, in the package and in
/// each `[target.<cfg>]` table.
///
/// The `_` spellings are the older names that Cargo still reads before the
/// 2024 edition.
const DEPENDENCY_TABLES: &[&str] = &[
    "dependencies",
    "dev-dependencies",
    "dev_dependencies",
    "build-dependencies",
    "build_dependencies",
];

/// One parsed `Cargo.toml` and the facts read from it.
#[derive(Debug)]
pub(super) struct Manifest {
    /// The manifest parsed as a TOML table.
    table: Table,
    /// The manifest has a `[package]` table.
    has_package: bool,
    /// The manifest has a `[lib]` table.
    has_lib_table: bool,
    /// The manifest has a `[[bin]]` table.
    has_bin_table: bool,
    /// Signals declared directly in the manifest text.
    declared_signals: SignalSet,
}

impl Manifest {
    /// Parse `Cargo.toml` text into a Manifest.
    ///
    /// The text is parsed once into its TOML table. Everything the Manifest
    /// answers, its Signals and its Workspace Scope, comes from that same
    /// parse. Text that is not valid TOML returns the TOML error.
    ///
    /// # Errors
    ///
    /// Returns the `toml` parse error when `text` is not valid TOML.
    pub(super) fn parse(text: &str) -> Result<Self, toml::de::Error> {
        parse_manifest(text)
    }

    /// Return every Signal this Manifest declares for a package in `dir`.
    ///
    /// Combines the manifest text signals with the package target layout
    /// signals probed beside `dir`.
    pub(super) fn signals(&self, dir: Option<&Path>) -> SignalSet {
        let mut signals = package_target_signals(self, dir);
        signals.merge(self.declared_signals);
        signals
    }

    /// Build the Workspace Scope this Manifest declares for the repository.
    ///
    /// `walk_root` is the repository root as the walk reaches it and `root`
    /// is the same root with symlinks resolved. A member glob that does not
    /// parse adds a warning.
    pub(super) fn workspace_scope(
        &self,
        walk_root: &Path,
        root: PathBuf,
        warnings: &mut Vec<String>,
    ) -> WorkspaceScope {
        WorkspaceScope::from_table(&self.table, walk_root, root, warnings)
    }
}

/// Parse `Cargo.toml` text into its TOML table and manifest facts.
///
/// The `toml` crate parses the text, so dotted keys and inline tables count
/// like table headers, and text inside a string never counts. Text that is
/// not valid TOML returns the TOML error. Cargo refuses to build such a
/// manifest, so its text says nothing reliable about the package.
fn parse_manifest(text: &str) -> Result<Manifest, toml::de::Error> {
    #[cfg(test)]
    count_parse();
    let table = toml::from_str::<Table>(text)?;
    let package = table.get("package").and_then(Value::as_table);
    let lib = table.get("lib").and_then(Value::as_table);
    let mut signals = SignalSet::default();
    let package_name = package
        .and_then(|package| package.get("name"))
        .and_then(Value::as_str);
    if package_name.is_some_and(|name| name.ends_with("-sys")) {
        signals.insert(Signal::SysCrate);
    }
    // `proc_macro` is the older spelling, which Cargo reads before the 2024
    // edition. Cargo also accepts a `proc-macro` element in `crate-type` (or
    // its underscore spelling) inside `[lib]`.
    let proc_macro = lib
        .and_then(|lib| lib.get("proc-macro").or_else(|| lib.get("proc_macro")))
        .and_then(Value::as_bool)
        == Some(true);
    let proc_macro_crate_type = lib.is_some_and(|lib| {
        ["crate-type", "crate_type"].into_iter().any(|key| {
            lib.get(key)
                .and_then(Value::as_array)
                .is_some_and(|kinds| kinds.iter().any(|kind| kind.as_str() == Some("proc-macro")))
        })
    });
    if proc_macro || proc_macro_crate_type {
        signals.insert(Signal::ProcMacro);
    }
    if table.get("features").is_some_and(Value::is_table) {
        signals.insert(Signal::Features);
    }
    if table.get("workspace").is_some_and(Value::is_table) {
        signals.insert(Signal::Workspace);
    }
    let bins = table.get("bin").and_then(Value::as_array);
    let has_package = package.is_some();
    let has_lib_table = lib.is_some();
    let has_bin_table = bins.is_some_and(|bins| bins.iter().any(Value::is_table));
    Ok(Manifest {
        table,
        has_package,
        has_lib_table,
        has_bin_table,
        declared_signals: signals,
    })
}

/// Return layout signals for a package manifest in `dir`.
fn package_target_signals(manifest: &Manifest, dir: Option<&Path>) -> SignalSet {
    let mut signals = SignalSet::default();
    let is_package = manifest.has_package || manifest.has_lib_table || manifest.has_bin_table;
    if !is_package {
        return signals;
    }
    let has_lib =
        manifest.has_lib_table || dir.is_some_and(|dir| is_regular_file(&dir.join("src/lib.rs")));
    if has_lib {
        signals.insert(Signal::LibraryTarget);
        return signals;
    }
    let has_bin =
        manifest.has_bin_table || dir.is_some_and(|dir| is_regular_file(&dir.join("src/main.rs")));
    if has_bin {
        signals.insert(Signal::BinaryOnly);
    }
    signals
}

/// Return `true` when `path` is a regular file and not a symlink.
///
/// Package target probing uses this policy: symlinked `src/lib.rs` or
/// `src/main.rs` files do not count as package targets.
fn is_regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_file())
}

/// Packages that the root manifest includes in the repository.
pub(super) struct WorkspaceScope {
    /// Repository root as the walk reaches it.
    walk_root: PathBuf,
    /// `walk_root` with symlinks resolved; manifest paths resolve against it.
    root: PathBuf,
    /// `[workspace] members` globs, relative to `root`.
    members: Vec<Pattern>,
    /// `[workspace] members` entries as directories; a package inside one is
    /// not excluded, as in Cargo.
    member_dirs: Vec<PathBuf>,
    /// `[workspace] exclude` directories; every package inside one is excluded.
    exclude: Vec<PathBuf>,
    /// Directories named by path dependencies, which are always included.
    dependencies: Vec<PathBuf>,
}

impl WorkspaceScope {
    /// Build a scope that includes no nested package.
    pub(super) fn empty(walk_root: &Path, root: PathBuf) -> Self {
        Self {
            walk_root: walk_root.to_path_buf(),
            root,
            members: Vec::new(),
            member_dirs: Vec::new(),
            exclude: Vec::new(),
            dependencies: Vec::new(),
        }
    }

    /// Read the scope from root manifest `table`.
    ///
    /// Reads `[workspace] members` and `exclude`, and the `path` of every
    /// dependency in the dependency tables, `[target.<cfg>]` tables and
    /// `[workspace.dependencies]`. A member glob that does not parse adds a
    /// warning.
    fn from_table(
        manifest: &Table,
        walk_root: &Path,
        root: PathBuf,
        warnings: &mut Vec<String>,
    ) -> Self {
        let mut scope = Self::empty(walk_root, root);
        let workspace = manifest.get("workspace").and_then(Value::as_table);
        for member in workspace_strings(workspace, "members") {
            let dir = scope.resolve(member);
            if let Ok(relative) = dir.strip_prefix(&scope.root) {
                match Pattern::new(&relative.to_string_lossy()) {
                    Ok(pattern) => {
                        scope.members.push(pattern);
                        scope.member_dirs.push(dir);
                    }
                    Err(error) => warnings.push(format!(
                        "skipped workspace member {member:?} in {}: {error}",
                        walk_root.join("Cargo.toml").display()
                    )),
                }
            }
        }
        for exclude in workspace_strings(workspace, "exclude") {
            let dir = scope.resolve(exclude);
            scope.exclude.push(dir);
        }
        for path in dependency_paths(manifest) {
            let dir = scope.resolve(path);
            scope.dependencies.push(dir);
        }
        scope
    }

    /// Resolve a manifest path against the root directory.
    fn resolve(&self, path: &str) -> PathBuf {
        normalize_path(&self.root.join(path))
    }

    /// Return `true` when the root manifest includes the package in `dir`.
    ///
    /// `dir` is a path the walk reached from `walk_root`. A path dependency
    /// is always included. A workspace member must match a `members` glob and
    /// sit outside every `exclude` directory, unless a `members` entry names
    /// it or a directory above it.
    pub(super) fn includes(&self, dir: &Path) -> bool {
        let Ok(relative) = dir.strip_prefix(&self.walk_root) else {
            return false;
        };
        let dir = self.root.join(relative);
        if self.dependencies.contains(&dir) {
            return true;
        }
        let excluded = self.exclude.iter().any(|exclude| dir.starts_with(exclude))
            && !self
                .member_dirs
                .iter()
                .any(|member| dir.starts_with(member));
        !excluded
            && self
                .members
                .iter()
                .any(|pattern| pattern.matches_path_with(relative, MEMBER_GLOB))
    }
}

/// Return the strings in the `key` array of the `[workspace]` table.
fn workspace_strings<'a>(workspace: Option<&'a Table>, key: &str) -> impl Iterator<Item = &'a str> {
    workspace
        .and_then(|workspace| workspace.get(key))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

/// Return the `path` of every dependency that the manifest declares.
fn dependency_paths(manifest: &Table) -> impl Iterator<Item = &str> {
    let targets = manifest
        .get("target")
        .and_then(Value::as_table)
        .into_iter()
        .flat_map(Table::values)
        .filter_map(Value::as_table);
    let workspace = manifest
        .get("workspace")
        .and_then(|workspace| workspace.get("dependencies"))
        .and_then(Value::as_table);
    std::iter::once(manifest)
        .chain(targets)
        .flat_map(|table| {
            DEPENDENCY_TABLES
                .iter()
                .filter_map(|key| table.get(*key).and_then(Value::as_table))
        })
        .chain(workspace)
        .flat_map(Table::values)
        .filter_map(|dependency| dependency.get("path").and_then(Value::as_str))
}

/// Remove `.` and `..` components from `path` without touching the file system.
///
/// A `..` removes the component before it. A `..` at the start of a relative
/// path stays, and a `..` right after the root is dropped.
pub(super) fn normalize_path(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match normalized.components().next_back() {
                Some(Component::Normal(_)) => {
                    normalized.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => normalized.push(component.as_os_str()),
            },
            _ => normalized.push(component.as_os_str()),
        }
    }
    normalized
}

#[cfg(test)]
std::thread_local! {
    /// Number of `Manifest::parse` calls made on this test thread.
    static PARSE_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Increment the test parse counter for this thread.
#[cfg(test)]
fn count_parse() {
    PARSE_COUNT.with(|count| count.set(count.get() + 1));
}

/// Reset the test parse counter for this thread.
#[cfg(test)]
pub(super) fn reset_parse_count() {
    PARSE_COUNT.with(|count| count.set(0));
}

/// Return the number of `Manifest::parse` calls made on this test thread.
#[cfg(test)]
pub(super) fn parse_count() -> usize {
    PARSE_COUNT.with(std::cell::Cell::get)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::{Manifest, is_regular_file, parse_count, reset_parse_count};
    use crate::route::signals::{Signal, SignalSet};

    /// Temporary directory tree removed when the test ends.
    struct TestDir {
        path: PathBuf,
    }

    impl TestDir {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("msrust-manifest-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("creates test directory");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }

        fn write(&self, relative: &str, contents: &str) -> PathBuf {
            let file = self.path.join(relative);
            if let Some(parent) = file.parent() {
                fs::create_dir_all(parent).expect("creates parent directory");
            }
            fs::write(&file, contents).expect("writes test file");
            file
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    /// Assert that `signals` holds exactly `expected` in enum order.
    #[track_caller]
    fn assert_signals(signals: SignalSet, expected: &[Signal]) {
        let actual: Vec<Signal> = signals.iter().collect();
        assert_eq!(actual, expected);
    }

    #[test]
    fn manifest_parse_exposes_signals_and_workspace_scope_from_one_parse() {
        reset_parse_count();
        let dir = TestDir::new("parse-shared");
        let manifest = Manifest::parse(
            "\
[package]
name = \"fixture-sys\"

[lib]
proc-macro = true

[features]
default = []

[workspace]
members = [\"crates/*\"]
exclude = [\"vendor\"]

[dependencies]
helper = { path = \"helper\" }
",
        )
        .expect("valid manifest parses");
        assert_eq!(parse_count(), 1, "one TOML parse builds the whole Manifest");

        assert_signals(
            manifest.signals(None),
            &[
                Signal::ProcMacro,
                Signal::LibraryTarget,
                Signal::Workspace,
                Signal::Features,
                Signal::SysCrate,
            ],
        );

        let mut warnings = Vec::new();
        let scope = manifest.workspace_scope(dir.path(), dir.path().to_path_buf(), &mut warnings);
        assert_eq!(warnings, Vec::<String>::new());
        assert!(scope.includes(&dir.path().join("crates/a")));
        assert!(!scope.includes(&dir.path().join("crates/a/inner")));
        assert!(scope.includes(&dir.path().join("helper")));
        assert!(!scope.includes(&dir.path().join("vendor/a")));
        assert!(!scope.includes(&dir.path().join("other/a")));
    }

    #[test]
    fn manifest_parse_counter_resets_per_thread() {
        reset_parse_count();
        assert_eq!(parse_count(), 0);
        let _manifest = Manifest::parse("[package]\nname = \"counted\"\n").expect("valid manifest");
        assert_eq!(parse_count(), 1);
        reset_parse_count();
        assert_eq!(parse_count(), 0);
    }

    #[test]
    fn regular_file_policy_accepts_only_regular_files() {
        let dir = TestDir::new("regular-file-policy");
        let file = dir.write("src/lib.rs", "pub fn ok() {}\n");
        assert!(is_regular_file(&file));
        assert!(!is_regular_file(dir.path()));
        assert!(!is_regular_file(&dir.path().join("missing.rs")));

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;

            let link = dir.path().join("src/lib-link.rs");
            symlink(&file, &link).expect("creates regular-file symlink");
            assert!(!is_regular_file(&link));

            let broken = dir.path().join("src/broken.rs");
            symlink(dir.path().join("missing.rs"), &broken).expect("creates broken symlink");
            assert!(!is_regular_file(&broken));
        }
    }
}
