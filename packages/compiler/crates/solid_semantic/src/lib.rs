//! Facts about a module, computed once on the untouched tree.
//!
//! Facts own their data and refer to the tree by `NodeId` and `SymbolId`, never by reference,
//! so nothing here can observe a tree that a later pass has changed.

use oxc_semantic::{Scoping, SemanticBuilder};
use solid_syntax::Module;

pub mod jsx;
pub mod lazy;
pub mod refresh;

pub use jsx::{Dynamic, JsxFacts};
pub use lazy::{LazySite, LazySites};
pub use refresh::{Component, RefreshFacts, RefreshMode, RefreshOptions, Registration, Signature};
pub mod source_names;
pub use source_names::{OptionsSlot, SourceName, SourceNames};

/// Which facts a caller needs. Analysis computes only these (and what they depend on).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Needs(u8);

impl Needs {
    pub const SCOPING: Self = Self(1);
    pub const JSX: Self = Self(2);
    pub const LAZY: Self = Self(4);
    pub const REFRESH: Self = Self(8);
    pub const SOURCE_NAMES: Self = Self(32);

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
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
}

impl Default for Options<'_> {
    fn default() -> Self {
        Self {
            static_marker: "@static",
            refresh: RefreshOptions::default(),
        }
    }
}

pub struct Facts {
    pub scoping: Scoping,
    jsx: Option<JsxFacts>,
    lazy: Option<LazySites>,
    refresh: Option<RefreshFacts>,
    source_names: Option<SourceNames>,
}

impl Facts {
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
}

/// Computes the facts `needs` asks for. Scopes are always built: every other fact reads them.
pub fn analyze(module: &Module<'_>, needs: Needs, options: &Options<'_>) -> Facts {
    let scoping = SemanticBuilder::new()
        .with_build_nodes(false)
        .build(&module.program)
        .semantic
        .into_scoping();
    let jsx = needs
        .contains(Needs::JSX)
        .then(|| jsx::analyze(module, &scoping, options));
    let lazy = needs
        .contains(Needs::LAZY)
        .then(|| lazy::analyze(&module.program, &scoping));
    let refresh = needs
        .contains(Needs::REFRESH)
        .then(|| refresh::analyze(module, &scoping, &options.refresh));
    let source_names = needs
        .contains(Needs::SOURCE_NAMES)
        .then(|| source_names::analyze(&module.program, &scoping));
    Facts {
        scoping,
        jsx,
        lazy,
        refresh,
        source_names,
    }
}
