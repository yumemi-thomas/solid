//! Facts about a module, computed once on the untouched tree.
//!
//! Facts own their data and refer to the tree by `NodeId` and `SymbolId`, never by reference,
//! so nothing here can observe a tree that a later pass has changed.

use oxc_semantic::{Scoping, SemanticBuilder, Stats};
use solid_syntax::Module;

pub mod bindings;
pub mod dce;
pub mod jsx;
pub mod lazy;
pub mod names;
pub mod refresh;
pub mod server;
pub mod shadowing;
pub mod show;
pub mod static_value;

pub use bindings::{BindingFacts, CollectAt, ModuleConstant, StaticValues, Visible};
pub use jsx::{Dynamic, Extents, JsxFacts};
pub use lazy::{LazySite, LazySites};
pub use names::TakenNames;
pub use refresh::{Component, RefreshFacts, RefreshMode, RefreshOptions, Registration, Signature};
pub use server::{ServerFacts, ServerOptions};
pub mod source_names;
pub use shadowing::{BuiltinShadowing, Shadowing};
pub use show::{Fallback, ShowChildren, ShowFacts, ShowForm, ShowLowering};
pub use source_names::{OptionsSlot, SourceName, SourceNames};
pub use static_value::StaticValue;

/// Which facts a caller needs. Analysis computes only these (and what they depend on).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Needs(u32);

impl Needs {
    pub const SCOPING: Self = Self(1);
    pub const JSX: Self = Self(2);
    pub const LAZY: Self = Self(4);
    pub const REFRESH: Self = Self(8);
    pub const SERVER: Self = Self(16);
    pub const SOURCE_NAMES: Self = Self(32);
    pub const DCE: Self = Self(64);
    /// The binding visible at each evaluable identifier of a JSX root, in the analyzed mode.
    pub const STATIC_VALUES: Self = Self(256);
    /// Every name a binding or reference spells, for generated names to avoid.
    pub const TAKEN_NAMES: Self = Self(512);
    /// Whether each JSX tag spelled like a built-in names a binding.
    pub const BUILTIN_SHADOWING: Self = Self(1024);
    /// The render plans of the JSX roots (built by `solid_plan`, after analysis).
    pub const PLANS: Self = Self(2048);
    /// The `<Show>` elements `lowerShow` rewrites (empty unless `Options::lower_show`).
    pub const SHOW: Self = Self(4096);

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether every flag is one of `allowed`'s.
    fn within(self, allowed: Self) -> bool {
        self.0 & !allowed.0 == 0
    }
}

impl std::ops::BitOr for Needs {
    type Output = Self;
    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

pub struct Options<'o> {
    /// The comment text that marks a JSX expression static, `@static` by default.
    pub static_marker: &'o str,
    pub refresh: RefreshOptions,
    pub server: ServerOptions<'o>,
    /// The built-in component names (`For`, `Show`, ...), for built-in shadowing.
    pub built_ins: &'o [&'o str],
    /// When the transform learns a statement's declarations, for static values.
    pub collect_at: CollectAt,
    /// `lowerShow` rewrites `<Show>` imported from the runtime or this module.
    pub lower_show: Option<&'o str>,
}

impl Default for Options<'_> {
    fn default() -> Self {
        Self {
            static_marker: "@static",
            refresh: RefreshOptions::default(),
            server: ServerOptions::default(),
            built_ins: &[],
            collect_at: CollectAt::default(),
            lower_show: None,
        }
    }
}

pub struct Facts {
    pub scoping: Scoping,
    jsx: Option<JsxFacts>,
    lazy: Option<LazySites>,
    refresh: Option<RefreshFacts>,
    source_names: Option<SourceNames>,
    server: Option<ServerFacts>,
    dce: Option<dce::DceFacts>,
    static_values: Option<StaticValues>,
    taken_names: Option<TakenNames>,
    builtin_shadowing: Option<BuiltinShadowing>,
    show: Option<ShowFacts>,
}

impl Facts {
    pub fn show(&self) -> &ShowFacts {
        self.show
            .as_ref()
            .expect("analysis was not asked for Needs::SHOW")
    }

    pub fn jsx(&self) -> &JsxFacts {
        self.jsx
            .as_ref()
            .expect("analysis was not asked for Needs::JSX")
    }

    pub fn lazy(&self) -> &LazySites {
        self.lazy
            .as_ref()
            .expect("analysis was not asked for Needs::LAZY")
    }

    pub fn refresh(&self) -> &RefreshFacts {
        self.refresh
            .as_ref()
            .expect("analysis was not asked for Needs::REFRESH")
    }

    pub fn source_names(&self) -> &SourceNames {
        self.source_names
            .as_ref()
            .expect("analysis was not asked for Needs::SOURCE_NAMES")
    }

    pub fn server(&self) -> &ServerFacts {
        self.server
            .as_ref()
            .expect("analysis was not asked for Needs::SERVER")
    }

    /// `None` when nothing is replaced on the client, so nothing can be orphaned.
    pub fn dce(&self) -> Option<&dce::DceFacts> {
        self.dce.as_ref()
    }

    pub fn static_values(&self) -> &StaticValues {
        self.static_values
            .as_ref()
            .expect("analysis was not asked for Needs::STATIC_VALUES")
    }

    pub fn taken_names(&self) -> &TakenNames {
        self.taken_names
            .as_ref()
            .expect("analysis was not asked for Needs::TAKEN_NAMES")
    }

    pub fn builtin_shadowing(&self) -> &BuiltinShadowing {
        self.builtin_shadowing
            .as_ref()
            .expect("analysis was not asked for Needs::BUILTIN_SHADOWING")
    }
}

/// Capacities for the semantic builder, from the source length: about the 90th percentile of
/// the corpus's counts per byte (nodes 0.20, scopes 0.009, symbols 0.017, references 0.028).
/// They only size the tables, so a denser module grows them instead; counting exactly would
/// cost one more walk of the whole tree.
fn estimated_stats(source_len: usize) -> Stats {
    let per = |bytes: usize| u32::try_from(source_len / bytes + 16).unwrap_or(u32::MAX);
    Stats::new(per(5), per(110), per(60), per(36))
}

/// Computes the facts `needs` asks for. Scopes are built unless the server fact is the only one
/// asked for and this file gives it nothing to read them for; node ids then stay the parser's,
/// which are just as unique.
pub fn analyze(module: &Module<'_>, needs: Needs, options: &Options<'_>) -> Facts {
    let server_only = needs.contains(Needs::SERVER) && needs.within(Needs::SERVER | Needs::DCE);
    let scoping = if server_only && !server::reads_scopes(module, &options.server) {
        Scoping::default()
    } else {
        SemanticBuilder::new()
            .with_build_nodes(false)
            .with_stats(estimated_stats(module.source().len()))
            .build(&module.program)
            .semantic
            .into_scoping()
    };
    let show = needs
        .contains(Needs::SHOW)
        .then(|| match options.lower_show {
            Some(module_name) => show::analyze(
                module,
                // A TSRX tree holds `<Show>` elements the source does not spell.
                module.is_tsrx() || module.source().contains("Show"),
                &scoping,
                module_name,
                options.built_ins,
                options.static_marker,
            ),
            None => ShowFacts::default(),
        });
    let jsx = needs
        .contains(Needs::JSX)
        .then(|| jsx::analyze(module, &scoping, options, show.as_ref()));
    let lazy = needs
        .contains(Needs::LAZY)
        .then(|| lazy::analyze(&module.program, &scoping));
    let refresh = needs
        .contains(Needs::REFRESH)
        .then(|| refresh::analyze(module, &scoping, &options.refresh));
    let source_names = needs
        .contains(Needs::SOURCE_NAMES)
        .then(|| source_names::analyze(&module.program, &scoping));
    let server = needs
        .contains(Needs::SERVER)
        .then(|| server::analyze(module, &scoping, &options.server));
    let dce = server
        .as_ref()
        .filter(|server| needs.contains(Needs::DCE) && server.replaces_on_client(&options.server))
        .map(|server| dce::analyze(&module.program, &scoping, server));
    // Static values need the reassigned names of the same scan that finds the taken names.
    let (taken_names, static_values) =
        if needs.contains(Needs::TAKEN_NAMES) || needs.contains(Needs::STATIC_VALUES) {
            let (taken, reassigned) = names::scan(&module.program, show.as_ref());
            let static_values = needs.contains(Needs::STATIC_VALUES).then(|| {
                bindings::analyze(
                    &module.program,
                    &scoping,
                    &reassigned,
                    options.collect_at,
                    show.as_ref(),
                )
            });
            (
                needs.contains(Needs::TAKEN_NAMES).then_some(taken),
                static_values,
            )
        } else {
            (None, None)
        };
    let builtin_shadowing = needs
        .contains(Needs::BUILTIN_SHADOWING)
        .then(|| shadowing::analyze(&module.program, &scoping, options.built_ins));
    Facts {
        scoping,
        jsx,
        lazy,
        refresh,
        source_names,
        server,
        dce,
        static_values,
        taken_names,
        builtin_shadowing,
        show,
    }
}
