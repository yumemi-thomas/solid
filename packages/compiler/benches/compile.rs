//! Compile-time benchmarks for the performance gate.
//!
//! Under CodSpeed (simulation mode) each benchmark reports instruction counts,
//! which do not depend on machine noise. Locally, `cargo bench --bench compile`
//! reports wall time through divan.
//!
//! Workloads: the committed Babel fixtures, and a fixed sample of the
//! real-world corpus when `node scripts/corpus.mjs fetch` has populated
//! `corpus/.cache` (CI fetches it first). The calls go through the same
//! functions the napi binding exports, so a rebuilt pipeline is measured on
//! the public contract.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use divan::Bencher;
use solidjs_compiler::{
    TransformDirectivesOptions, TransformLazyOptions, TransformOptions, TransformRefreshOptions,
    TransformSourceNamesOptions, transform, transform_directives, transform_lazy,
    transform_refresh, transform_source_names,
};

fn main() {
    divan::main();
}

struct Input {
    filename: String,
    code: String,
}

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn fixtures(directory: &str, file: &str, extension: &str) -> Vec<Input> {
    let root = crate_dir().join("../babel-plugin/test").join(directory);
    let mut names: Vec<_> = fs::read_dir(&root)
        .unwrap_or_else(|error| panic!("{}: {error}", root.display()))
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
        .into_iter()
        .filter_map(|name| {
            let code = fs::read_to_string(root.join(&name).join(file)).ok()?;
            Some(Input {
                filename: format!("{name}{extension}"),
                code,
            })
        })
        .collect()
}

fn dom_fixtures() -> &'static [Input] {
    static INPUTS: OnceLock<Vec<Input>> = OnceLock::new();
    INPUTS.get_or_init(|| fixtures("__dom_fixtures__", "code.js", ".jsx"))
}

fn ssr_fixtures() -> &'static [Input] {
    static INPUTS: OnceLock<Vec<Input>> = OnceLock::new();
    INPUTS.get_or_init(|| fixtures("__ssr_fixtures__", "code.js", ".jsx"))
}

fn universal_fixtures() -> &'static [Input] {
    static INPUTS: OnceLock<Vec<Input>> = OnceLock::new();
    INPUTS.get_or_init(|| fixtures("__universal_fixtures__", "code.js", ".jsx"))
}

fn tsrx_fixtures() -> &'static [Input] {
    static INPUTS: OnceLock<Vec<Input>> = OnceLock::new();
    INPUTS.get_or_init(|| fixtures("__tsrx_dom_fixtures__", "code.tsrx", ".tsrx"))
}

/// Every tenth JSX file of every fetched corpus source, in a stable order.
fn corpus_sample() -> &'static [Input] {
    static INPUTS: OnceLock<Vec<Input>> = OnceLock::new();
    INPUTS.get_or_init(|| {
        let cache = crate_dir().join("corpus/.cache");
        let mut files = Vec::new();
        let Ok(entries) = fs::read_dir(&cache) else {
            return files;
        };
        let mut checkouts: Vec<_> = entries
            .filter_map(|entry| entry.ok())
            .map(|e| e.path())
            .collect();
        checkouts.sort();
        for checkout in checkouts {
            if !checkout.join(".corpus-complete").exists() {
                continue;
            }
            let mut found = Vec::new();
            collect_jsx(&checkout, &mut found);
            found.sort();
            for (index, path) in found.into_iter().enumerate() {
                if index % 10 != 0 {
                    continue;
                }
                let filename = path
                    .strip_prefix(&checkout)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                if let Ok(code) = fs::read_to_string(&path) {
                    files.push(Input { filename, code });
                }
            }
        }
        files
    })
}

fn collect_jsx(directory: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.filter_map(|entry| entry.ok()) {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            if !matches!(
                name.as_ref(),
                "node_modules" | "dist" | ".output" | "build" | "coverage"
            ) {
                collect_jsx(&path, out);
            }
        } else if name.ends_with(".tsx") || name.ends_with(".jsx") {
            out.push(path);
        }
    }
}

fn jsx_options(filename: &str, generate: &str, hydratable: bool) -> TransformOptions {
    TransformOptions {
        filename: Some(filename.to_owned()),
        generate: Some(generate.to_owned()),
        hydratable: Some(hydratable),
        ..TransformOptions::default()
    }
}

fn compile_all(inputs: &[Input], generate: &str, hydratable: bool) -> usize {
    let mut bytes = 0;
    for input in inputs {
        let result = transform(
            input.code.clone(),
            Some(jsx_options(&input.filename, generate, hydratable)),
        );
        bytes += result.map(|out| out.code.len()).unwrap_or(0);
    }
    bytes
}

mod fixtures {
    use super::*;

    #[divan::bench]
    fn dom(bencher: Bencher) {
        bencher.bench(|| compile_all(dom_fixtures(), "dom", false));
    }

    #[divan::bench]
    fn dom_hydratable(bencher: Bencher) {
        bencher.bench(|| compile_all(dom_fixtures(), "dom", true));
    }

    #[divan::bench]
    fn ssr_hydratable(bencher: Bencher) {
        bencher.bench(|| compile_all(ssr_fixtures(), "ssr", true));
    }

    #[divan::bench]
    fn universal(bencher: Bencher) {
        bencher.bench(|| compile_all(universal_fixtures(), "universal", false));
    }

    #[divan::bench]
    fn tsrx_dom(bencher: Bencher) {
        bencher.bench(|| compile_all(tsrx_fixtures(), "dom", false));
    }
}

/// The chain @solidjs/vite-plugin runs today, string to string.
fn vite_chain(input: &Input, ssr: bool) -> usize {
    let lazy = transform_lazy(
        input.code.clone(),
        Some(TransformLazyOptions {
            filename: Some(input.filename.clone()),
            source_map: Some(true),
        }),
    );
    let Ok(mut code) = lazy.map(|out| out.code) else {
        return 0;
    };
    if !ssr {
        let refresh = transform_refresh(
            code.clone(),
            Some(TransformRefreshOptions {
                filename: Some(input.filename.clone()),
                bundler: Some("vite".to_owned()),
                fix_render: Some(true),
                jsx: Some(false),
                import_source: Some("solid-js/refresh".to_owned()),
                source_map: Some(true),
                ..TransformRefreshOptions::default()
            }),
        );
        if let Ok(out) = refresh {
            code = out.code;
        }
    }
    let mut options = jsx_options(&input.filename, if ssr { "ssr" } else { "dom" }, true);
    options.dev = Some(!ssr);
    options.source_map = Some(true);
    transform(code, Some(options))
        .map(|out| out.code.len())
        .unwrap_or(0)
}

mod corpus {
    use super::*;

    #[divan::bench]
    fn vite_client_dev(bencher: Bencher) {
        bencher.bench(|| {
            corpus_sample()
                .iter()
                .map(|input| vite_chain(input, false))
                .sum::<usize>()
        });
    }

    #[divan::bench]
    fn vite_ssr(bencher: Bencher) {
        bencher.bench(|| {
            corpus_sample()
                .iter()
                .map(|input| vite_chain(input, true))
                .sum::<usize>()
        });
    }

    /// The chain's steps alone, to see what each whole-file pass costs.
    #[divan::bench]
    fn lazy(bencher: Bencher) {
        bencher.bench(|| {
            corpus_sample()
                .iter()
                .map(|input| {
                    transform_lazy(
                        input.code.clone(),
                        Some(TransformLazyOptions {
                            filename: Some(input.filename.clone()),
                            source_map: Some(true),
                        }),
                    )
                    .map(|out| out.code.len())
                    .unwrap_or(0)
                })
                .sum::<usize>()
        });
    }

    #[divan::bench]
    fn source_names(bencher: Bencher) {
        bencher.bench(|| {
            corpus_sample()
                .iter()
                .map(|input| {
                    transform_source_names(
                        input.code.clone(),
                        Some(TransformSourceNamesOptions {
                            filename: Some(input.filename.clone()),
                            source_map: Some(true),
                            ..TransformSourceNamesOptions::default()
                        }),
                    )
                    .map(|out| out.code.len())
                    .unwrap_or(0)
                })
                .sum::<usize>()
        });
    }

    #[divan::bench]
    fn refresh(bencher: Bencher) {
        bencher.bench(|| {
            corpus_sample()
                .iter()
                .map(|input| {
                    transform_refresh(
                        input.code.clone(),
                        Some(TransformRefreshOptions {
                            filename: Some(input.filename.clone()),
                            bundler: Some("vite".to_owned()),
                            fix_render: Some(true),
                            jsx: Some(false),
                            import_source: Some("solid-js/refresh".to_owned()),
                            source_map: Some(true),
                            ..TransformRefreshOptions::default()
                        }),
                    )
                    .map(|out| out.code.len())
                    .unwrap_or(0)
                })
                .sum::<usize>()
        });
    }

    #[divan::bench]
    fn jsx_dom_hydratable_dev(bencher: Bencher) {
        bencher.bench(|| {
            corpus_sample()
                .iter()
                .map(|input| {
                    let mut options = jsx_options(&input.filename, "dom", true);
                    options.dev = Some(true);
                    options.source_map = Some(true);
                    transform(input.code.clone(), Some(options))
                        .map(|out| out.code.len())
                        .unwrap_or(0)
                })
                .sum::<usize>()
        });
    }

    #[divan::bench]
    fn server_fn(bencher: Bencher) {
        bencher.bench(|| {
            corpus_sample()
                .iter()
                .map(|input| {
                    transform_directives(
                        input.code.clone(),
                        Some(TransformDirectivesOptions {
                            filename: Some(input.filename.clone()),
                            root: Some("/".to_owned()),
                            mode: Some("server".to_owned()),
                            ..TransformDirectivesOptions::default()
                        }),
                    )
                    .map(|out| out.code.len())
                    .unwrap_or(0)
                })
                .sum::<usize>()
        });
    }
}
