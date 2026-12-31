//! Manifest interpretation and Repository Scan across explicit files and repositories.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use glob::{MatchOptions, Pattern};
use toml::{Table, Value};

use super::signals::{self, Signal, SignalSet};
use crate::error::CliError;

/// Maximum number of `.rs` files read during one repository scan.
pub(crate) const MAX_RS_FILES: usize = 2000;

/// Maximum size in bytes of a file read during a repository scan.
const MAX_FILE_BYTES: u64 = 1_000_000;

/// Signals, warnings, and file-cap status from one Repository Scan.
#[derive(Debug)]
pub(super) struct ScanResult {
    /// Detected signals.
    pub(super) signals: SignalSet,
    /// One-line warnings for unreadable, non-UTF-8, or unparseable inputs.
    pub(super) warnings: Vec<String>,
    /// Whether the repository scan hit the `.rs` file limit.
    pub(super) truncated_rs_files: bool,
}

/// Run one Repository Scan over explicit files and an optional repository.
///
/// Explicit files are scanned in request order, then the repository is walked.
/// A repository root that holds a `Cargo.toml` reads it first and skips the
/// files of every nested package outside its Workspace Scope.
///
/// # Errors
///
/// Returns a file error when an explicit file cannot be read or when the
/// repository path is missing, not a directory, or cannot be scanned.
pub(super) fn scan(files: &[PathBuf], repo: Option<&Path>) -> Result<ScanResult, CliError> {
    let mut state = ScanState {
        signals: SignalSet::default(),
        rs_files: 0,
        truncated: false,
        warnings: Vec::new(),
        explicit: HashMap::new(),
    };
    for path in files {
        let manifest = match file_kind(path) {
            FileKind::Manifest => {
                let text = read_file(path)?;
                collect_manifest_signals(path, &text, &mut state.signals, &mut state.warnings)
            }
            FileKind::RustSource => {
                let text = read_file(path)?;
                state.signals.merge(signals::source_signals(&text));
                if is_in_tests_directory(path) {
                    state.signals.insert(Signal::TestsDirectory);
                }
                None
            }
            FileKind::Other => None,
        };
        state.explicit.insert(path_key(path), manifest);
    }
    if let Some(repo) = repo {
        scan_repo(repo, &mut state)?;
    }
    Ok(ScanResult {
        signals: state.signals,
        warnings: state.warnings,
        truncated_rs_files: state.truncated,
    })
}

/// Signals and counters collected during one Repository Scan.
struct ScanState {
    /// Detected signals.
    signals: SignalSet,
    /// Number of `.rs` files read so far.
    rs_files: usize,
    /// Whether another `.rs` file was skipped after the cap.
    truncated: bool,
    /// One-line warnings for entries skipped during the walk.
    warnings: Vec<String>,
    /// Explicit `--file` paths already read, mapped to their parsed manifest table.
    explicit: HashMap<PathBuf, Option<Table>>,
}

/// How scanning interprets a file path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileKind {
    /// A `Cargo.toml` manifest.
    Manifest,
    /// A `.rs` Rust source file.
    RustSource,
    /// Any other file, which contributes no signals.
    Other,
}

/// Classify `path` by the same file-kind rule for explicit files and repo walks.
fn file_kind(path: &Path) -> FileKind {
    let is_manifest = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name == "Cargo.toml");
    if is_manifest {
        FileKind::Manifest
    } else if path.extension().is_some_and(|extension| extension == "rs") {
        FileKind::RustSource
    } else {
        FileKind::Other
    }
}

/// Return a comparable path key, resolving symlinks when `path` exists.
fn path_key(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| normalize_path(path))
}

/// Read a file as UTF-8 text, naming the path on failure.
fn read_file(path: &Path) -> Result<String, CliError> {
    fs::read_to_string(path).map_err(|error| {
        let message = format!("cannot read {}: {error}", path.display());
        CliError::file_io(message, error)
    })
}

/// Add manifest signals for `text`, warning once when its TOML does not parse.
///
/// Returns the parsed TOML table when parsing succeeds so an explicit root
/// manifest can still supply the repository scope without reading it twice.
fn collect_manifest_signals(
    path: &Path,
    text: &str,
    signals: &mut SignalSet,
    warnings: &mut Vec<String>,
) -> Option<Table> {
    match parse_manifest(text) {
        Ok(parsed) => {
            let resolved = fs::canonicalize(path).ok();
            let dir = resolved
                .as_deref()
                .and_then(Path::parent)
                .or_else(|| path.parent());
            signals.merge(package_target_signals(&parsed.manifest, dir));
            signals.merge(parsed.manifest.signals);
            Some(parsed.table)
        }
        Err(error) => {
            warnings.push(manifest_parse_warning(path, &error));
            None
        }
    }
}

/// Format a one-line warning for manifest `path` that is not valid TOML.
fn manifest_parse_warning(path: &Path, error: &toml::de::Error) -> String {
    format!(
        "cannot parse {}: {}",
        path.display(),
        error.message().replace('\n', " ")
    )
}

/// Format a one-line warning that root manifest `path` failed and was skipped.
fn root_manifest_warning(action: &str, path: &Path, cause: &str) -> String {
    format!(
        "cannot {action} root manifest {}: {cause}; skipped its signals and nested packages",
        path.display()
    )
}

/// Return `true` when the file's immediate parent directory is named `tests`.
fn is_in_tests_directory(path: &Path) -> bool {
    path.parent()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .is_some_and(|name| name == "tests")
}

/// Collect signals from a repository walk.
///
/// A root that holds a `Cargo.toml` reads it first and skips the files of
/// every nested package the manifest does not include. A root without a
/// manifest keeps scanning every crate under it.
fn scan_repo(root: &Path, state: &mut ScanState) -> Result<(), CliError> {
    let metadata = fs::metadata(root).map_err(|error| directory_error(root, error))?;
    if !metadata.is_dir() {
        return Err(CliError::file(format!(
            "not a directory: {}",
            root.display()
        )));
    }
    let read_dir = fs::read_dir(root).map_err(|error| directory_error(root, error))?;
    let manifest = scan_root_manifest(root, state);
    walk_entries(root, read_dir, true, manifest.as_ref(), state);
    Ok(())
}

/// Walk entries from one open repository directory in deterministic name order.
///
/// `included` tells whether the root manifest includes the package that owns
/// `dir`. The walk reads files only in included packages, but it still
/// descends through other packages to reach included packages nested in them.
fn walk_entries(
    dir: &Path,
    read_dir: fs::ReadDir,
    included: bool,
    manifest: Option<&RootManifest>,
    state: &mut ScanState,
) {
    let mut entries = Vec::new();
    for entry in read_dir {
        match entry {
            Ok(entry) => entries.push(entry),
            Err(error) => state
                .warnings
                .push(format!("skipped directory {}: {error}", dir.display())),
        }
    }
    entries.sort_by_key(fs::DirEntry::file_name);

    for entry in entries {
        let path = entry.path();
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) => {
                state
                    .warnings
                    .push(format!("skipped {}: {error}", path.display()));
                continue;
            }
        };
        let file_type = metadata.file_type();
        if file_type.is_symlink() {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if file_type.is_dir() {
            if name == "target" || name.starts_with('.') {
                continue;
            }
            let included = package_included(manifest, &path).unwrap_or(included);
            match fs::read_dir(&path) {
                Ok(child_dir) => {
                    if included && name == "tests" {
                        state.signals.insert(Signal::TestsDirectory);
                    }
                    walk_entries(&path, child_dir, included, manifest, state);
                }
                Err(error) => {
                    state
                        .warnings
                        .push(format!("skipped directory {}: {error}", path.display()));
                }
            }
        } else if included && file_type.is_file() {
            if manifest.is_some_and(|manifest| manifest.path == path)
                || state.explicit.contains_key(&path_key(&path))
            {
                continue;
            }
            scan_file(&path, metadata.len(), state);
        }
    }
}

/// Scan one repository file when its kind and size qualify.
fn scan_file(path: &Path, size: u64, state: &mut ScanState) {
    match file_kind(path) {
        FileKind::Manifest => {
            if size > MAX_FILE_BYTES {
                return;
            }
            let Some(text) = read_repo_file(path, &mut state.warnings) else {
                return;
            };
            let _ = collect_manifest_signals(path, &text, &mut state.signals, &mut state.warnings);
        }
        FileKind::RustSource => {
            if size > MAX_FILE_BYTES {
                return;
            }
            if state.rs_files >= MAX_RS_FILES {
                state.truncated = true;
                return;
            }
            let Some(text) = read_repo_file(path, &mut state.warnings) else {
                return;
            };
            state.rs_files += 1;
            state.signals.merge(signals::source_signals(&text));
        }
        FileKind::Other => {}
    }
}

/// Read a repository file as UTF-8, recording a warning instead of failing.
fn read_repo_file(path: &Path, warnings: &mut Vec<String>) -> Option<String> {
    match fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(error) => {
            warnings.push(format!("skipped {}: {error}", path.display()));
            None
        }
    }
}

/// Root `Cargo.toml` read before the repository walk.
struct RootManifest {
    /// Path of the root manifest as the walk reaches it.
    path: PathBuf,
    /// Packages the root manifest includes.
    scope: RepoScope,
}

/// Read the root manifest and record the packages it includes.
///
/// Returns `None` when the root holds no `Cargo.toml`. A root manifest that
/// cannot be read or parsed still counts as present, so the walk skips nested
/// packages that it cannot prove are included. A broken symlink counts as a
/// manifest that cannot be read.
fn scan_root_manifest(root: &Path, state: &mut ScanState) -> Option<RootManifest> {
    let path = root.join("Cargo.toml");
    let present = match fs::metadata(&path) {
        Ok(metadata) => metadata.is_file(),
        Err(_) => fs::symlink_metadata(&path).is_ok(),
    };
    if !present {
        return None;
    }
    let real_root = fs::canonicalize(root).unwrap_or_else(|_| normalize_path(root));
    if let Some(explicit_manifest) = state.explicit.get(&path_key(&path)) {
        let scope = match explicit_manifest {
            Some(table) => RepoScope::from_table(table, root, real_root, &mut state.warnings),
            None => RepoScope::empty(root, real_root),
        };
        return Some(RootManifest { path, scope });
    }
    let scope = match root_manifest_text(&path, &mut state.warnings) {
        Some(text) => match parse_manifest(&text) {
            Ok(ParsedManifest { table, manifest }) => {
                state
                    .signals
                    .merge(package_target_signals(&manifest, Some(root)));
                state.signals.merge(manifest.signals);
                RepoScope::from_table(&table, root, real_root, &mut state.warnings)
            }
            Err(error) => {
                state.warnings.push(root_manifest_warning(
                    "parse",
                    &path,
                    &error.message().replace('\n', " "),
                ));
                RepoScope::empty(root, real_root)
            }
        },
        None => RepoScope::empty(root, real_root),
    };
    Some(RootManifest { path, scope })
}

/// Read the root manifest text, recording a warning when it cannot be read.
fn root_manifest_text(path: &Path, warnings: &mut Vec<String>) -> Option<String> {
    let text = fs::metadata(path).and_then(|metadata| {
        if metadata.len() > MAX_FILE_BYTES {
            Ok(None)
        } else {
            fs::read_to_string(path).map(Some)
        }
    });
    match text {
        Ok(Some(text)) => Some(text),
        Ok(None) => {
            warnings.push(root_manifest_warning(
                "read",
                path,
                &format!("larger than {MAX_FILE_BYTES} bytes"),
            ));
            None
        }
        Err(error) => {
            warnings.push(root_manifest_warning("read", path, &error.to_string()));
            None
        }
    }
}

/// Return whether the root manifest includes the package in `dir`.
///
/// Returns `None` when `dir` holds no package or the root has no manifest, so
/// `dir` belongs to the same package as its parent.
fn package_included(manifest: Option<&RootManifest>, dir: &Path) -> Option<bool> {
    let manifest = manifest?;
    has_file(&dir.join("Cargo.toml")).then(|| manifest.scope.includes(dir))
}

/// Glob options for `[workspace] members`, as Cargo expands them.
///
/// Cargo matches one directory level per pattern segment, so `*` and `?`
/// never match a `/`. `walk_entries` still skips dot-directories, so it never
/// scans a `.hidden` crate even though `require_literal_leading_dot: false`
/// lets `*` match its name.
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

/// Packages that the root manifest includes in the repository.
struct RepoScope {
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

impl RepoScope {
    /// Build a scope that includes no nested package.
    fn empty(walk_root: &Path, root: PathBuf) -> Self {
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
    fn includes(&self, dir: &Path) -> bool {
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
fn normalize_path(path: &Path) -> PathBuf {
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

/// Facts read from one parsed `Cargo.toml` file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Manifest {
    /// The manifest has a `[package]` table.
    has_package: bool,
    /// The manifest has a `[lib]` table.
    has_lib_table: bool,
    /// The manifest has a `[[bin]]` table.
    has_bin_table: bool,
    /// Signals declared directly in the manifest text.
    signals: SignalSet,
}

/// One parsed `Cargo.toml`: its TOML table and the manifest facts read from it.
#[derive(Debug)]
struct ParsedManifest {
    /// The manifest parsed as a TOML table.
    table: Table,
    /// Target tables and signals read from `table`.
    manifest: Manifest,
}

/// Parse `Cargo.toml` text into its TOML table and manifest facts.
///
/// The `toml` crate parses the text, so dotted keys and inline tables count
/// like table headers, and text inside a string never counts. Text that is
/// not valid TOML returns the TOML error. Cargo refuses to build such a
/// manifest, so its text says nothing reliable about the package.
fn parse_manifest(text: &str) -> Result<ParsedManifest, toml::de::Error> {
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
    let manifest = Manifest {
        has_package: package.is_some(),
        has_lib_table: lib.is_some(),
        has_bin_table: bins.is_some_and(|bins| bins.iter().any(Value::is_table)),
        signals,
    };
    Ok(ParsedManifest { table, manifest })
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
fn is_regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_file())
}

/// Return `true` when `path` is a file, following symlinks.
fn has_file(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|metadata| metadata.is_file())
}

/// Map an I/O failure on a directory to a path-naming error.
fn directory_error(path: &Path, error: io::Error) -> CliError {
    let message = format!("cannot read directory {}: {error}", path.display());
    CliError::file_io(message, error)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::{MAX_FILE_BYTES, MAX_RS_FILES, ScanResult, scan};
    use crate::route::signals::{Signal, SignalSet};

    /// Temporary directory tree removed when the test ends.
    struct TestDir {
        path: PathBuf,
    }

    impl TestDir {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("msrust-scan-{}-{name}", std::process::id()));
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

        fn write_bytes(&self, relative: &str, contents: &[u8]) -> PathBuf {
            let file = self.path.join(relative);
            if let Some(parent) = file.parent() {
                fs::create_dir_all(parent).expect("creates parent directory");
            }
            fs::write(&file, contents).expect("writes test bytes");
            file
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    /// Scan one explicit manifest file and return the result.
    fn scan_manifest(dir: &TestDir, case: &str, text: &str) -> ScanResult {
        let manifest = dir.write(&format!("{case}/Cargo.toml"), text);
        scan(&[manifest], None).expect("explicit manifest scan succeeds")
    }

    /// Scan one repository and return the result.
    fn scan_repo(dir: &TestDir) -> ScanResult {
        scan(&[], Some(dir.path())).expect("repository scan succeeds")
    }

    /// Write a nested package with `source` in `src/lib.rs`.
    fn write_crate(dir: &TestDir, relative: &str, source: &str) {
        dir.write(
            &format!("{relative}/Cargo.toml"),
            "[package]\nname = \"crate\"\n",
        );
        dir.write(&format!("{relative}/src/lib.rs"), source);
    }

    /// Assert that `signals` holds exactly `expected` in enum order.
    #[track_caller]
    fn assert_signals(signals: SignalSet, expected: &[Signal]) {
        let actual: Vec<Signal> = signals.iter().collect();
        assert_eq!(actual, expected);
    }

    #[test]
    fn manifest_tables_and_proc_macro_signals() {
        let dir = TestDir::new("manifest-tables");
        let result = scan_manifest(
            &dir,
            "case",
            "\
[package]
name = \"fixture-sys\"
version = \"0.1.0\"

[lib]
proc-macro = true

[features]
default = []

[workspace]
members = []
",
        );
        assert_eq!(result.warnings, Vec::<String>::new());
        assert_signals(
            result.signals,
            &[
                Signal::ProcMacro,
                Signal::LibraryTarget,
                Signal::Workspace,
                Signal::Features,
                Signal::SysCrate,
            ],
        );
    }

    #[test]
    fn manifest_binary_sections_and_comments() {
        let dir = TestDir::new("manifest-binary");
        let result = scan_manifest(
            &dir,
            "bin",
            "\
# [features]
[package]
name = \"fixture-bin\"

[[bin]]
name = \"fixture-bin\"
path = \"src/main.rs\"
",
        );
        assert_eq!(result.warnings, Vec::<String>::new());
        assert_signals(result.signals, &[Signal::BinaryOnly]);

        let no_proc_macro = scan_manifest(&dir, "no-macro", "[lib]\nproc-macro = false\n");
        assert_signals(no_proc_macro.signals, &[Signal::LibraryTarget]);
    }

    #[test]
    fn manifest_proc_macro_only_inside_lib_registers() {
        let dir = TestDir::new("manifest-proc-macro-lib");
        let result = scan_manifest(
            &dir,
            "case",
            "\
[package]
name = \"not-a-macro\"

[package.metadata]
proc-macro = true
",
        );
        assert!(!result.signals.contains(Signal::ProcMacro));
        assert_signals(result.signals, &[]);
    }

    #[test]
    fn manifest_workspace_header_inside_a_multi_line_string_is_ignored() {
        let dir = TestDir::new("manifest-multiline-string");
        let result = scan_manifest(
            &dir,
            "case",
            "\
[package]
name = \"in-string\"
description = \"\"\"
[workspace]
[features]
\"\"\"
",
        );
        assert_signals(result.signals, &[]);
    }

    #[test]
    fn manifest_dotted_keys_and_inline_tables_follow_toml() {
        let dir = TestDir::new("manifest-dotted-inline");
        let dotted = scan_manifest(
            &dir,
            "dotted",
            "\
package.name = \"foo-sys\"
lib.proc-macro = true
features.default = []
workspace.members = [\"a\"]
",
        );
        assert_signals(
            dotted.signals,
            &[
                Signal::ProcMacro,
                Signal::LibraryTarget,
                Signal::Workspace,
                Signal::Features,
                Signal::SysCrate,
            ],
        );

        let inline = scan_manifest(
            &dir,
            "inline",
            "\
package = { name = \"foo-sys\" }
lib = { proc-macro = true }
bin = [{ name = \"tool\", path = \"src/tool.rs\" }]
features = { default = [] }
workspace = { members = [\"a\"] }
",
        );
        assert_signals(
            inline.signals,
            &[
                Signal::ProcMacro,
                Signal::LibraryTarget,
                Signal::Workspace,
                Signal::Features,
                Signal::SysCrate,
            ],
        );
    }

    #[test]
    fn manifest_proc_macro_spellings_and_crate_type_arrays() {
        let dir = TestDir::new("manifest-proc-macro-spellings");
        for (case, text, expected) in [
            (
                "older",
                "[lib]\nproc_macro = true\n",
                vec![Signal::ProcMacro, Signal::LibraryTarget],
            ),
            (
                "false",
                "[lib]\nproc_macro = false\n",
                vec![Signal::LibraryTarget],
            ),
            (
                "crate-type",
                "[lib]\ncrate-type = [\"proc-macro\"]\n",
                vec![Signal::ProcMacro, Signal::LibraryTarget],
            ),
            (
                "crate_type",
                "[lib]\ncrate_type = [\"proc-macro\"]\n",
                vec![Signal::ProcMacro, Signal::LibraryTarget],
            ),
            (
                "cdylib",
                "[lib]\ncrate-type = [\"cdylib\", \"proc-macro\"]\n",
                vec![Signal::ProcMacro, Signal::LibraryTarget],
            ),
            (
                "rlib",
                "[lib]\ncrate_type = [\"rlib\", \"proc-macro\"]\n",
                vec![Signal::ProcMacro, Signal::LibraryTarget],
            ),
            (
                "dotted",
                "lib.crate-type = [\"proc-macro\"]\n",
                vec![Signal::ProcMacro, Signal::LibraryTarget],
            ),
            (
                "inline",
                "lib = { crate-type = [\"proc-macro\"] }\n",
                vec![Signal::ProcMacro, Signal::LibraryTarget],
            ),
        ] {
            let result = scan_manifest(&dir, case, text);
            assert_signals(result.signals, &expected);
        }

        for (case, text) in [
            ("lib-kind", "[lib]\ncrate-type = [\"lib\"]\n"),
            (
                "rlib-cdylib",
                "[lib]\ncrate-type = [\"rlib\", \"cdylib\"]\n",
            ),
            ("underscore-kind", "[lib]\ncrate-type = [\"proc_macro\"]\n"),
            ("proc-macro2", "[lib]\ncrate-type = [\"proc-macro2\"]\n"),
            ("non-strings", "[lib]\ncrate-type = [1, true]\n"),
            ("string", "[lib]\ncrate-type = \"proc-macro\"\n"),
            ("underscore-string", "[lib]\ncrate_type = \"proc-macro\"\n"),
            ("bool", "[lib]\ncrate-type = true\n"),
        ] {
            let result = scan_manifest(&dir, case, text);
            assert_signals(result.signals, &[Signal::LibraryTarget]);
        }

        for (case, text) in [
            (
                "package",
                "[package]\nname = \"not-a-macro\"\ncrate-type = [\"proc-macro\"]\n",
            ),
            (
                "package-underscore",
                "[package]\nname = \"not-a-macro\"\ncrate_type = [\"proc-macro\"]\n",
            ),
            (
                "package-metadata",
                "[package.metadata]\ncrate-type = [\"proc-macro\"]\n",
            ),
            ("top-level", "crate-type = [\"proc-macro\"]\n"),
            (
                "lib-metadata",
                "[lib]\n[lib.metadata]\ncrate-type = [\"proc-macro\"]\n",
            ),
        ] {
            let result = scan_manifest(&dir, case, text);
            assert!(!result.signals.contains(Signal::ProcMacro), "{case}");
        }

        let both = scan_manifest(
            &dir,
            "both",
            "[lib]\nproc-macro = true\ncrate-type = [\"proc-macro\"]\n",
        );
        assert_signals(both.signals, &[Signal::ProcMacro, Signal::LibraryTarget]);
    }

    #[test]
    fn manifest_invalid_toml_warns_without_signals() {
        let dir = TestDir::new("manifest-invalid");
        for (case, text) in [
            (
                "syntax",
                "[package]\nname = \"broken-sys\"\n\n[features]\n\n[dependencies\n",
            ),
            (
                "duplicate",
                "[package]\nname = \"twice-sys\"\n\n[package]\nversion = \"0.1.0\"\n",
            ),
        ] {
            let path = dir.write(&format!("{case}/Cargo.toml"), text);
            let result = scan(&[path.clone()], None).expect("explicit manifest scan succeeds");
            assert_signals(result.signals, &[]);
            assert_eq!(result.warnings.len(), 1, "{case}: {:?}", result.warnings);
            let warning = &result.warnings[0];
            assert_eq!(warning.lines().count(), 1, "{warning}");
            assert!(warning.contains(&path.display().to_string()), "{warning}");
            assert!(warning.contains("cannot parse"), "{warning}");
        }
    }

    #[test]
    fn manifest_counts_workspace_sub_tables_as_workspaces() {
        let dir = TestDir::new("manifest-workspace-subtables");
        for (case, text) in [
            ("metadata", "[workspace.metadata]\nx = 1\n"),
            ("dependencies", "[workspace.dependencies]\nfoo = \"1\"\n"),
            ("package", "[workspace.package]\nversion = \"0.1.0\"\n"),
            ("lints", "[workspace.lints.clippy]\nall = \"warn\"\n"),
        ] {
            let result = scan_manifest(&dir, case, text);
            assert_signals(result.signals, &[Signal::Workspace]);
        }
    }

    #[test]
    fn explicit_manifest_probes_package_targets() {
        let dir = TestDir::new("manifest-targets");
        dir.write("lib/Cargo.toml", "[package]\nname = \"lib\"\n");
        dir.write("lib/src/lib.rs", "pub fn ok() {}\n");
        let lib = scan(&[dir.path().join("lib/Cargo.toml")], None)
            .expect("explicit manifest scan succeeds");
        assert_signals(lib.signals, &[Signal::LibraryTarget]);

        dir.write("bin/Cargo.toml", "[package]\nname = \"bin\"\n");
        dir.write("bin/src/main.rs", "fn main() {}\n");
        let binary = scan(&[dir.path().join("bin/Cargo.toml")], None)
            .expect("explicit manifest scan succeeds");
        assert_signals(binary.signals, &[Signal::BinaryOnly]);

        dir.write("mixed/Cargo.toml", "[package]\nname = \"mixed\"\n");
        dir.write("mixed/src/lib.rs", "pub fn ok() {}\n");
        dir.write("mixed/src/main.rs", "fn main() {}\n");
        let mixed = scan(&[dir.path().join("mixed/Cargo.toml")], None)
            .expect("explicit manifest scan succeeds");
        assert_signals(mixed.signals, &[Signal::LibraryTarget]);

        let empty = scan_manifest(&dir, "empty", "[package]\nname = \"empty\"\n");
        assert_signals(empty.signals, &[]);
    }

    #[test]
    fn explicit_source_file_in_tests_directory_appends_tests_signal() {
        let dir = TestDir::new("explicit-tests");
        let tests_file = dir.write("tests/smoke.rs", "pub unsafe fn works() {}\n");
        let result = scan(&[tests_file], None).expect("explicit file scan succeeds");
        assert_signals(
            result.signals,
            &[Signal::UnsafeCode, Signal::TestsDirectory],
        );
        assert_eq!(result.warnings, Vec::<String>::new());

        let plain = dir.write("plain.rs", "pub fn ok() {}\n");
        let result = scan(&[plain], None).expect("explicit file scan succeeds");
        assert_signals(result.signals, &[]);
    }

    #[test]
    fn explicit_non_rust_file_produces_no_signals_or_warning() {
        let dir = TestDir::new("explicit-other");
        for (relative, contents) in [
            ("notes.md", "unsafe { panic!(); }\n"),
            ("notes.txt", "#[repr(C)]\n"),
            ("tests/notes.md", "unsafe {}\n"),
        ] {
            let path = dir.write(relative, contents);
            let result = scan(&[path], None).expect("explicit non-Rust file scan succeeds");
            assert_signals(result.signals, &[]);
            assert_eq!(result.warnings, Vec::<String>::new());
        }
        let binary = dir.write_bytes("notes.bin", &[0xff, 0xfe, b'\n']);
        let result = scan(&[binary], None).expect("explicit non-UTF-8 non-Rust file is ignored");
        assert_signals(result.signals, &[]);
        assert_eq!(result.warnings, Vec::<String>::new());

        let missing = dir.path().join("missing.md");
        let result = scan(&[missing], None).expect("missing non-Rust explicit file is ignored");
        assert_signals(result.signals, &[]);
        assert_eq!(result.warnings, Vec::<String>::new());
    }

    #[test]
    fn explicit_root_manifest_is_not_processed_twice_by_repo_walk() {
        let dir = TestDir::new("explicit-root-manifest-repo");
        dir.write(
            "Cargo.toml",
            "[package]\nname = \"root-sys\"\n\n[lib]\nproc-macro = true\n\n\
             [features]\n\n[workspace]\nmembers = [\"crates/*\"]\n",
        );
        dir.write("src/lib.rs", "pub fn ok() {}\n");
        write_crate(&dir, "crates/member", "pub unsafe fn member() {}\n");
        let repo_only = scan_repo(&dir);
        let dotted_manifest = dir.path().join(".").join("Cargo.toml");
        let combined = scan(&[dotted_manifest], Some(dir.path())).expect("combined scan succeeds");
        assert_eq!(combined.warnings, repo_only.warnings);
        assert_eq!(combined.signals, repo_only.signals);
        assert_signals(
            combined.signals,
            &[
                Signal::UnsafeCode,
                Signal::ProcMacro,
                Signal::LibraryTarget,
                Signal::Workspace,
                Signal::Features,
                Signal::SysCrate,
            ],
        );

        let invalid_dir = TestDir::new("explicit-invalid-root-manifest-repo");
        let invalid_manifest = invalid_dir.write(
            "Cargo.toml",
            "[package]\nname = \"broken-sys\"\n\n[dependencies\n",
        );
        write_crate(
            &invalid_dir,
            "crates/vendor",
            "pub fn excluded() { panic!(\"vendor\"); }\n",
        );
        let combined = scan(&[invalid_manifest.clone()], Some(invalid_dir.path()))
            .expect("combined scan succeeds");
        assert_eq!(combined.warnings.len(), 1, "{:?}", combined.warnings);
        assert!(
            combined.warnings[0].contains(&invalid_manifest.display().to_string()),
            "{:?}",
            combined.warnings
        );
        assert!(
            combined.warnings[0].contains("cannot parse"),
            "{:?}",
            combined.warnings
        );
        assert_signals(combined.signals, &[]);
    }

    #[cfg(unix)]
    #[test]
    fn explicit_symlinked_root_manifest_keeps_package_target_signals_with_repo() {
        use std::os::unix::fs::symlink;

        let repo = TestDir::new("explicit-symlink-manifest-repo");
        repo.write("Cargo.toml", "[package]\nname = \"root\"\n\n[features]\n");
        repo.write("src/lib.rs", "pub unsafe fn ok() {}\n");
        let elsewhere = TestDir::new("explicit-symlink-manifest-elsewhere");
        let link = elsewhere.path().join("Cargo.toml");
        symlink(repo.path().join("Cargo.toml"), &link).expect("creates manifest symlink");

        let repo_only = scan_repo(&repo);
        let combined = scan(&[link], Some(repo.path())).expect("combined scan succeeds");
        assert_eq!(combined.warnings, repo_only.warnings);
        assert_eq!(combined.signals, repo_only.signals);
        assert_signals(
            combined.signals,
            &[Signal::UnsafeCode, Signal::LibraryTarget, Signal::Features],
        );
    }

    #[test]
    fn explicit_nested_manifest_is_not_processed_twice_by_repo_walk() {
        let dir = TestDir::new("explicit-nested-manifest-repo");
        dir.write("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n");
        let broken = dir.write(
            "crates/broken/Cargo.toml",
            "[package]\nname = \"broken-sys\"\n\n[dependencies\n",
        );
        dir.write("crates/ok/src/lib.rs", "pub fn ok() {}\n");
        let combined = scan(&[broken.clone()], Some(dir.path())).expect("combined scan succeeds");
        assert_eq!(combined.warnings.len(), 1, "{:?}", combined.warnings);
        assert!(
            combined.warnings[0].contains(&broken.display().to_string()),
            "{:?}",
            combined.warnings
        );
        assert_signals(combined.signals, &[Signal::Workspace]);
    }

    #[test]
    fn repo_walk_adds_tests_signal_for_included_tests_directory() {
        let dir = TestDir::new("repo-tests-directory");
        dir.write("Cargo.toml", "[package]\nname = \"root\"\n");
        dir.write("src/lib.rs", "pub fn ok() {}\n");
        dir.write("tests/smoke.rs", "pub fn helper() {}\n");
        let result = scan_repo(&dir);
        assert_signals(
            result.signals,
            &[Signal::TestsDirectory, Signal::LibraryTarget],
        );
        assert_eq!(result.warnings, Vec::<String>::new());
        assert!(!result.truncated_rs_files);
    }

    #[test]
    fn repo_walk_keeps_only_dependency_table_paths() {
        let dir = TestDir::new("repo-dependency-paths");
        dir.write(
            "Cargo.toml",
            r#"
[package]
name = "root"

[package.metadata.demo]
path = "meta"

[lib]
path = "src/lib.rs"

[[bin]]
name = "tool"
path = "src/main.rs"

[workspace.metadata]
fixture = { path = "workspace-meta" }

[dependencies]
inline = { path = "inline" }
dotted.path = "dotted"
version-only = "1"
nested = { version = "1", features = { path = "nested-feature" } }

[dependencies.table]
path = "table"

[dev-dependencies]
dev = { path = "dev" }

[build-dependencies]
build = { path = "build" }

[target.'cfg(unix)'.dependencies]
unix = { path = "unix" }

[target.'cfg(windows)'.dev-dependencies]
windows-dev = { path = "windows-dev" }

[workspace.dependencies]
shared = { path = "shared" }

[patch.crates-io]
patched = { path = "patched" }
"#,
        );
        dir.write("src/lib.rs", "pub fn ok() {}\n");
        for relative in [
            "inline",
            "dotted",
            "table",
            "dev",
            "build",
            "unix",
            "windows-dev",
            "shared",
        ] {
            write_crate(&dir, relative, "pub unsafe fn included() {}\n");
        }
        for relative in [
            "meta",
            "workspace-meta",
            "version-only",
            "nested-feature",
            "patched",
        ] {
            write_crate(
                &dir,
                relative,
                "pub fn excluded() { panic!(\"excluded\"); }\n",
            );
        }
        let result = scan_repo(&dir);
        assert_eq!(result.warnings, Vec::<String>::new());
        assert!(result.signals.contains(Signal::UnsafeCode));
        assert!(!result.signals.contains(Signal::Panic));
    }

    #[test]
    fn workspace_tables_in_strings_and_dotted_keys_follow_toml() {
        let quoted = TestDir::new("repo-workspace-quoted");
        quoted.write(
            "Cargo.toml",
            "[package]\nname = \"root\"\ndescription = \"\"\"\n[workspace]\nmembers = [\"vendor\"]\n\"\"\"\n",
        );
        write_crate(
            &quoted,
            "vendor",
            "pub fn excluded() { panic!(\"vendor\"); }\n",
        );
        let result = scan_repo(&quoted);
        assert!(!result.signals.contains(Signal::Panic));

        let dotted = TestDir::new("repo-workspace-dotted");
        dotted.write("Cargo.toml", "workspace.members = [\"crates/*\"]\n");
        write_crate(&dotted, "crates/a", "pub unsafe fn included() {}\n");
        let result = scan_repo(&dotted);
        assert!(result.signals.contains(Signal::UnsafeCode));

        let multi_line = TestDir::new("repo-workspace-multiline");
        multi_line.write(
            "Cargo.toml",
            "[workspace]\nmembers = [\n    \"crates/*\", # comment with ] and '\n    'tools/x',\n]\n",
        );
        write_crate(&multi_line, "crates/a", "pub unsafe fn included() {}\n");
        write_crate(&multi_line, "tools/x", "pub unsafe fn included() {}\n");
        let result = scan_repo(&multi_line);
        assert!(result.signals.contains(Signal::UnsafeCode));
    }

    #[test]
    fn member_globs_match_one_directory_level_per_segment() {
        let dir = TestDir::new("repo-member-globs");
        dir.write(
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/*\", \"tools/[ab]?\", \"deep/**/leaf\", \"./dot/x\"]\n",
        );
        for relative in [
            "crates/a",
            "tools/a1",
            "tools/bz",
            "deep/leaf",
            "deep/x/y/leaf",
            "dot/x",
        ] {
            write_crate(&dir, relative, "pub unsafe fn included() {}\n");
        }
        for relative in [
            "crates/a/b",
            "crates",
            "tools/c1",
            "tools/a",
            "deep/x/other",
            "other/a",
        ] {
            write_crate(
                &dir,
                relative,
                "pub fn excluded() { panic!(\"excluded\"); }\n",
            );
        }
        let result = scan_repo(&dir);
        assert_eq!(result.warnings, Vec::<String>::new());
        assert!(result.signals.contains(Signal::UnsafeCode));
        assert!(!result.signals.contains(Signal::Panic));
    }

    #[test]
    fn exclude_skips_every_package_inside_the_directory() {
        let dir = TestDir::new("repo-exclude-dir");
        dir.write(
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/*\", \"crates/*/inner\"]\nexclude = [\"crates/excluded\"]\n",
        );
        write_crate(&dir, "crates/included", "pub unsafe fn included() {}\n");
        write_crate(
            &dir,
            "crates/included/inner",
            "pub unsafe fn included() {}\n",
        );
        write_crate(
            &dir,
            "crates/excluded",
            "pub fn excluded() { panic!(\"excluded\"); }\n",
        );
        write_crate(
            &dir,
            "crates/excluded/inner",
            "pub fn excluded() { panic!(\"excluded\"); }\n",
        );
        let result = scan_repo(&dir);
        assert!(result.signals.contains(Signal::UnsafeCode));
        assert!(!result.signals.contains(Signal::Panic));
    }

    #[test]
    fn exclude_is_a_directory_not_a_glob() {
        let dir = TestDir::new("repo-exclude-literal");
        dir.write(
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/*\"]\nexclude = [\"crates/ex*\"]\n",
        );
        write_crate(&dir, "crates/excluded", "pub unsafe fn included() {}\n");
        let result = scan_repo(&dir);
        assert!(result.signals.contains(Signal::UnsafeCode));
    }

    #[test]
    fn member_directories_and_path_dependencies_override_exclude() {
        let dir = TestDir::new("repo-member-override");
        dir.write(
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/*\", \"crates/kept\"]\nexclude = [\"crates\", \"vendor\"]\n\n\
             [dependencies]\nhelper = { path = \"vendor/helper\" }\n",
        );
        write_crate(&dir, "crates/kept", "pub unsafe fn included() {}\n");
        write_crate(&dir, "vendor/helper", "pub unsafe fn included() {}\n");
        write_crate(
            &dir,
            "crates/other",
            "pub fn excluded() { panic!(\"excluded\"); }\n",
        );
        write_crate(
            &dir,
            "vendor/other",
            "pub fn excluded() { panic!(\"excluded\"); }\n",
        );
        let result = scan_repo(&dir);
        assert!(result.signals.contains(Signal::UnsafeCode));
        assert!(!result.signals.contains(Signal::Panic));
    }

    #[test]
    fn members_outside_the_root_or_with_a_bad_glob_do_not_override_exclude() {
        let parent = TestDir::new("repo-member-parent");
        parent.write(
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/*\", \"..\"]\nexclude = [\"crates/probe\"]\n",
        );
        write_crate(
            &parent,
            "crates/probe",
            "pub fn excluded() { panic!(\"probe\"); }\n",
        );
        write_crate(&parent, "crates/other", "pub unsafe fn included() {}\n");
        let result = scan_repo(&parent);
        assert_eq!(result.warnings, Vec::<String>::new());
        assert!(result.signals.contains(Signal::UnsafeCode));
        assert!(!result.signals.contains(Signal::Panic));

        let bad_glob = TestDir::new("repo-member-bad-glob");
        bad_glob.write(
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/[a\", \"crates/*\"]\nexclude = [\"crates/[a\"]\n",
        );
        write_crate(
            &bad_glob,
            "crates/[a",
            "pub fn excluded() { panic!(\"bad\"); }\n",
        );
        write_crate(&bad_glob, "crates/b", "pub unsafe fn included() {}\n");
        let result = scan_repo(&bad_glob);
        assert_eq!(result.warnings.len(), 1, "{:?}", result.warnings);
        assert!(
            result.warnings[0].contains("crates/[a"),
            "{:?}",
            result.warnings
        );
        assert!(result.signals.contains(Signal::UnsafeCode));
        assert!(!result.signals.contains(Signal::Panic));
    }

    #[test]
    fn path_entries_normalize_dots_and_parent_segments() {
        let dir = TestDir::new("repo-path-normalize");
        dir.write(
            "Cargo.toml",
            "[workspace]\nmembers = [\"./dot/x\"]\n\n\
             [dependencies]\nhelper = { path = \"./sub/../helper\" }\n",
        );
        write_crate(&dir, "dot/x", "pub unsafe fn included() {}\n");
        write_crate(&dir, "helper", "pub unsafe fn included() {}\n");
        let result = scan_repo(&dir);
        assert_eq!(result.warnings, Vec::<String>::new());
        assert!(result.signals.contains(Signal::UnsafeCode));
    }

    #[test]
    fn repeated_double_star_globs_fail_without_backtracking_forever() {
        let dir = TestDir::new("repo-repeated-double-star");
        let pattern = ["**/a"; 12].join("/");
        dir.write(
            "Cargo.toml",
            &format!("[workspace]\nmembers = [\"{pattern}/x\"]\n"),
        );
        let deep = ["a"; 30].join("/");
        write_crate(&dir, &deep, "pub fn excluded() { panic!(\"deep\"); }\n");
        write_crate(&dir, &format!("{deep}/x"), "pub unsafe fn included() {}\n");
        let result = scan_repo(&dir);
        assert!(result.signals.contains(Signal::UnsafeCode));
        assert!(!result.signals.contains(Signal::Panic));
    }

    #[test]
    fn invalid_explicit_manifest_warns_once_and_keeps_other_files() {
        let dir = TestDir::new("explicit-invalid-accumulate");
        let bad_manifest = dir.write(
            "Cargo.toml",
            "[package]\nname = \"broken-sys\"\n\n[features]\n\n[dependencies\n",
        );
        let good_file = dir.write("good.rs", "pub unsafe fn good() {}\n");
        let result =
            scan(&[bad_manifest.clone(), good_file], None).expect("explicit file scan succeeds");
        assert!(result.signals.contains(Signal::UnsafeCode));
        assert!(!result.signals.contains(Signal::SysCrate));
        assert_eq!(result.warnings.len(), 1, "{:?}", result.warnings);
        let warning = &result.warnings[0];
        assert_eq!(warning.lines().count(), 1, "{warning}");
        assert!(
            warning.contains(&bad_manifest.display().to_string()),
            "{warning}"
        );
        assert!(warning.contains("cannot parse"), "{warning}");
    }

    #[test]
    fn invalid_nested_manifest_warns_once_and_keeps_valid_crates() {
        let dir = TestDir::new("nested-invalid-accumulate");
        dir.write(
            "Cargo.toml",
            "[package]\nname = \"root\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
             [workspace]\nmembers = [\"crates/*\"]\n",
        );
        dir.write("src/lib.rs", "pub fn ok() {}\n");
        let broken_manifest = dir.write(
            "crates/broken/Cargo.toml",
            "[package]\nname = \"broken-sys\"\n\n[lib]\nproc-macro = true\n\n[features]\n\n\
             [dependencies\n",
        );
        dir.write("crates/broken/src/lib.rs", "pub fn ok() {}\n");
        write_crate(&dir, "crates/good", "pub unsafe fn good() {}\n");
        let result = scan_repo(&dir);
        assert!(result.signals.contains(Signal::UnsafeCode));
        assert!(!result.signals.contains(Signal::SysCrate));
        assert!(!result.signals.contains(Signal::ProcMacro));
        assert_eq!(result.warnings.len(), 1, "{:?}", result.warnings);
        let warning = &result.warnings[0];
        assert_eq!(warning.lines().count(), 1, "{warning}");
        assert!(
            warning.contains(&broken_manifest.display().to_string()),
            "{warning}"
        );
        assert!(warning.contains("cannot parse"), "{warning}");
    }

    #[test]
    fn root_manifest_failures_warn_and_skip_nested_packages() {
        let invalid = TestDir::new("root-invalid");
        let invalid_manifest = invalid.write(
            "Cargo.toml",
            "[package]\nname = \"root\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies\n",
        );
        write_crate(
            &invalid,
            "vendor",
            "pub fn excluded() { panic!(\"vendor\"); }\n",
        );
        let result = scan_repo(&invalid);
        assert_eq!(result.warnings.len(), 1, "{:?}", result.warnings);
        let warning = &result.warnings[0];
        assert_eq!(warning.lines().count(), 1, "{warning}");
        assert!(
            warning.starts_with("cannot parse root manifest "),
            "{warning}"
        );
        assert!(
            warning.contains(&invalid_manifest.display().to_string()),
            "{warning}"
        );
        assert!(
            warning.contains("skipped its signals and nested packages"),
            "{warning}"
        );
        assert!(!result.signals.contains(Signal::Panic));

        let oversized = TestDir::new("root-oversized");
        let oversized_manifest =
            oversized.write_bytes("Cargo.toml", &vec![b'#'; (MAX_FILE_BYTES + 1) as usize]);
        write_crate(
            &oversized,
            "vendor",
            "pub fn excluded() { panic!(\"vendor\"); }\n",
        );
        let result = scan_repo(&oversized);
        assert_eq!(result.warnings.len(), 1, "{:?}", result.warnings);
        let warning = &result.warnings[0];
        assert_eq!(warning.lines().count(), 1, "{warning}");
        assert!(
            warning.starts_with("cannot read root manifest "),
            "{warning}"
        );
        assert!(
            warning.contains(&oversized_manifest.display().to_string()),
            "{warning}"
        );
        assert!(
            warning.contains(&format!("larger than {MAX_FILE_BYTES} bytes")),
            "{warning}"
        );
        assert!(
            warning.contains("skipped its signals and nested packages"),
            "{warning}"
        );
        assert!(!result.signals.contains(Signal::Panic));
    }

    #[cfg(unix)]
    #[test]
    fn broken_root_manifest_symlink_warns_and_skips_nested_packages() {
        use std::os::unix::fs::symlink;

        let dir = TestDir::new("root-broken-symlink");
        let manifest = dir.path().join("Cargo.toml");
        symlink("missing.toml", &manifest).expect("creates manifest symlink");
        write_crate(
            &dir,
            "vendor",
            "pub fn excluded() { panic!(\"vendor\"); }\n",
        );
        let result = scan_repo(&dir);
        assert_eq!(result.warnings.len(), 1, "{:?}", result.warnings);
        let warning = &result.warnings[0];
        assert_eq!(warning.lines().count(), 1, "{warning}");
        assert!(
            warning.starts_with("cannot read root manifest "),
            "{warning}"
        );
        assert!(
            warning.contains(&manifest.display().to_string()),
            "{warning}"
        );
        assert!(
            warning.contains("skipped its signals and nested packages"),
            "{warning}"
        );
        assert!(!result.signals.contains(Signal::Panic));
    }

    #[test]
    fn repo_walk_skips_oversized_files() {
        let dir = TestDir::new("repo-oversized-files");
        dir.write("Cargo.toml", "[package]\nname = \"root\"\n");
        dir.write("src/lib.rs", "pub fn ok() {}\n");
        let oversized = format!("// {}\nunsafe {{ }}\n", "x".repeat(MAX_FILE_BYTES as usize));
        dir.write("src/huge.rs", &oversized);
        let result = scan_repo(&dir);
        assert_signals(result.signals, &[Signal::LibraryTarget]);
        assert_eq!(result.warnings, Vec::<String>::new());
        assert!(!result.truncated_rs_files);
    }

    #[test]
    fn repo_scan_reports_truncation_after_rs_file_cap() {
        let dir = TestDir::new("repo-rs-cap");
        for index in 0..MAX_RS_FILES {
            dir.write(&format!("src/f{index:04}.rs"), "pub fn ok() {}\n");
        }
        dir.write("src/z_extra.rs", "pub unsafe fn skipped() {}\n");
        let result = scan_repo(&dir);
        assert!(result.truncated_rs_files);
        assert_eq!(result.warnings, Vec::<String>::new());
        assert_signals(result.signals, &[]);
    }

    #[test]
    fn scan_errors_on_missing_explicit_file_and_invalid_repo() {
        let dir = TestDir::new("scan-errors");
        let missing = dir.path().join("missing.rs");
        let error = scan(&[missing], None).expect_err("missing file must fail");
        assert!(error.is_file());

        let plain = dir.write("plain.rs", "pub fn ok() {}\n");
        let error = scan(&[], Some(&plain)).expect_err("plain file repo must fail");
        assert!(error.is_file());
    }
}
