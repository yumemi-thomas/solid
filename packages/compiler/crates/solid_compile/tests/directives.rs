//! `transform_directives` behaviour the differential harness cannot see: what goes to stderr.

use solid_compile::{DirectivesOptions, Severity, transform_directives};

fn options(client: bool, dev: bool) -> DirectivesOptions<'static> {
    DirectivesOptions {
        filename: Some("/project/src/eval.ts"),
        root: Some("/project"),
        client,
        dev,
        directive: None,
        source_map: false,
        register: None,
        create: None,
    }
}

const EVAL: &str = r#"
import { secret } from "./server-only";
export const run = async () => { "use server"; return secret; };
export const evaluate = (code: string) => eval(code);
"#;

/// The legacy pass printed this line with `eprintln!`; the host prints the warning the same way.
#[test]
fn a_direct_eval_skips_removal_with_a_warning_in_development() {
    let output = transform_directives(EVAL, &options(true, true)).unwrap();
    let warnings: Vec<_> = output
        .diagnostics
        .iter()
        .map(|d| (d.severity, d.message.as_str()))
        .collect();
    assert_eq!(
        warnings,
        [(
            Severity::Warning,
            "server-functions: skipping dead-code elimination for this module because it contains a direct eval() call"
        )]
    );
    assert!(output.code.contains("./server-only"), "{}", output.code);
}

#[test]
fn production_and_server_builds_do_not_warn() {
    for (client, dev) in [(true, false), (false, true), (false, false)] {
        let output = transform_directives(EVAL, &options(client, dev)).unwrap();
        assert!(output.diagnostics.is_empty(), "client={client} dev={dev}");
    }
}

/// Removal needs orphans: a function that referenced nothing frees nothing, so no warning.
#[test]
fn nothing_to_remove_means_no_warning() {
    let source = r#"export const ping = async () => { "use server"; }; eval("1");"#;
    let output = transform_directives(source, &options(true, true)).unwrap();
    assert!(output.diagnostics.is_empty());
}

#[test]
fn a_filename_is_required() {
    let options = DirectivesOptions {
        filename: None,
        ..options(false, false)
    };
    let error = transform_directives("", &options).err().unwrap();
    assert_eq!(
        error.message,
        "transformDirectives requires a `filename` option (function IDs hash the file path)"
    );
}
