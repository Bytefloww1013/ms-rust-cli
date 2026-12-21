//! Rule table from detected signals to guideline ids and sections.

/// Signal detected in source text, a manifest, or a repository layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Signal {
    /// A Rust `unsafe` block or function.
    UnsafeCode,
    /// An FFI marker such as `extern "C"` or `#[no_mangle]`.
    Ffi,
    /// A `macro_rules!` definition in source.
    MacroRules,
    /// A `proc-macro = true` entry or `crate-type = ["proc-macro"]` in a manifest.
    ProcMacro,
    /// An `async fn` or `.await` in source.
    Async,
    /// A panic-prone macro or method call in source.
    Panic,
    /// A static or thread-local item in source.
    Statics,
    /// A test attribute in source.
    TestAttribute,
    /// A `tests/` directory in a repository.
    TestsDirectory,
    /// A package with a library target.
    LibraryTarget,
    /// A package with only a binary target.
    BinaryOnly,
    /// A `[workspace]` table in a manifest.
    Workspace,
    /// A `[features]` table in a manifest.
    Features,
    /// A package name ending in `-sys`.
    SysCrate,
}

/// Guideline id or section slug selected by a rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Target {
    /// One guideline selected by its normalized id.
    Guideline(&'static str),
    /// Every guideline in the section selected by its slug.
    Section(&'static str),
}

/// One rule mapping a signal to guidelines and a reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Rule {
    /// Signal that activates the rule.
    pub(crate) signal: Signal,
    /// Guideline ids or section slugs selected by the rule.
    pub(crate) targets: &'static [Target],
    /// One-line reason shown for every selected guideline.
    pub(crate) reason: &'static str,
}

/// Rule table for routing source, manifest, and repository signals.
pub(crate) static RULES: &[Rule] = &[
    Rule {
        signal: Signal::UnsafeCode,
        targets: &[
            Target::Guideline("M-UNSAFE"),
            Target::Guideline("M-UNSAFE-IMPLIES-UB"),
            Target::Guideline("M-UNSOUND"),
        ],
        reason: "`unsafe` block or item needs a safety reason and must stay sound",
    },
    Rule {
        signal: Signal::Ffi,
        targets: &[Target::Section("ffi-guidelines")],
        reason: r#"`extern "C"`, `no_mangle`, or `repr(C)` crosses the FFI boundary"#,
    },
    Rule {
        signal: Signal::MacroRules,
        targets: &[Target::Section("macros-guidelines")],
        reason: "`macro_rules!` defines a declarative macro in source",
    },
    Rule {
        signal: Signal::ProcMacro,
        targets: &[Target::Section("macros-guidelines")],
        reason: r#"`proc-macro = true` or `crate-type = ["proc-macro"]` declares a procedural macro crate"#,
    },
    Rule {
        signal: Signal::Async,
        targets: &[Target::Guideline("M-YIELD-POINTS")],
        reason: "`async fn` or `.await` needs yield points in long-running work",
    },
    Rule {
        signal: Signal::Panic,
        targets: &[
            Target::Guideline("M-PANIC-CONTINUATION"),
            Target::Guideline("M-PANIC-IS-STOP"),
            Target::Guideline("M-PANIC-MESSAGE"),
            Target::Guideline("M-PANIC-ON-BUG"),
        ],
        reason: "`panic!`, `unwrap(`, or `expect(` can stop the program",
    },
    Rule {
        signal: Signal::Statics,
        targets: &[Target::Guideline("M-AVOID-STATICS")],
        reason: "`static mut`, `thread_local!`, or `lazy_static!` adds shared state",
    },
    Rule {
        signal: Signal::TestAttribute,
        targets: &[
            Target::Guideline("M-INTEGRATION-TESTS"),
            Target::Guideline("M-TEST-UTIL"),
            Target::Guideline("M-TAUTOLOGICAL-TESTS"),
        ],
        reason: "`#[cfg(test)]` or `#[test]` marks test code",
    },
    Rule {
        signal: Signal::TestsDirectory,
        targets: &[
            Target::Guideline("M-INTEGRATION-TESTS"),
            Target::Guideline("M-TEST-UTIL"),
            Target::Guideline("M-TAUTOLOGICAL-TESTS"),
        ],
        reason: "`tests/` directory holds integration tests",
    },
    Rule {
        signal: Signal::LibraryTarget,
        targets: &[
            Target::Section("libraries-building-guidelines"),
            Target::Section("libraries-interoperability-guidelines"),
            Target::Section("libraries-resilience-guidelines"),
            Target::Section("libraries-ux-guidelines"),
        ],
        reason: "package has a library target, so library guidelines apply",
    },
    Rule {
        signal: Signal::BinaryOnly,
        targets: &[Target::Section("application-guidelines")],
        reason: "package has only a binary target, so application guidelines apply",
    },
    Rule {
        signal: Signal::Workspace,
        targets: &[Target::Section("project-guidelines")],
        reason: "`Cargo.toml` declares a `[workspace]`",
    },
    Rule {
        signal: Signal::Features,
        targets: &[Target::Section("libraries-building-guidelines")],
        reason: "`Cargo.toml` declares a `[features]` table",
    },
    Rule {
        signal: Signal::SysCrate,
        targets: &[Target::Section("libraries-building-guidelines")],
        reason: "package name ends in `-sys`, so library building guidelines apply",
    },
];

#[cfg(test)]
mod tests {
    use super::{RULES, Target};
    use crate::corpus::corpus;
    use std::collections::HashSet;

    #[test]
    fn every_rule_target_exists_in_the_corpus() {
        let corpus = corpus();
        for rule in RULES {
            assert!(!rule.targets.is_empty(), "{:?} has no targets", rule.signal);
            for target in rule.targets {
                match target {
                    Target::Guideline(id) => {
                        assert!(
                            corpus.guideline(id).is_some(),
                            "missing guideline id {id} for {:?}",
                            rule.signal
                        );
                    }
                    Target::Section(slug) => {
                        assert!(
                            corpus.section_by_slug(slug).is_some(),
                            "missing section slug {slug} for {:?}",
                            rule.signal
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn rule_table_has_one_rule_per_signal_and_nonempty_reasons() {
        let mut seen = HashSet::new();
        for rule in RULES {
            assert!(
                seen.insert(rule.signal),
                "duplicate rule for {:?}",
                rule.signal
            );
            assert_ne!(rule.reason.trim(), "");
            assert!(!rule.reason.contains('\n'), "reason is not one line");
        }
    }
}
