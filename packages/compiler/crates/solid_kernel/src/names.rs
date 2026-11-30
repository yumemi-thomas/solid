//! Generated names and helper imports, shared by every root a pass emits.

use rustc_hash::{FxHashMap, FxHashSet};

/// Allocates generated local names: `base`, then `base2`, `base3`... (Babel's `generateUid`
/// numbering). A candidate the module already spells, or one handed out before (under any
/// base), is skipped and still consumes its number. Each base counts on its own and never
/// resets, so names follow the order they are asked for.
#[derive(Clone)]
pub struct Names<'t> {
    taken: &'t dyn Fn(&str) -> bool,
    counters: FxHashMap<String, u32>,
    generated: FxHashSet<String>,
}

impl<'t> Names<'t> {
    pub fn new(taken: &'t dyn Fn(&str) -> bool) -> Self {
        Self {
            taken,
            counters: FxHashMap::default(),
            generated: FxHashSet::default(),
        }
    }

    pub fn fresh(&mut self, base: &str) -> String {
        if !self.counters.contains_key(base) {
            self.counters.insert(base.to_owned(), 0);
        }
        let counter = self.counters.get_mut(base).expect("inserted above");
        loop {
            *counter += 1;
            let candidate = if *counter == 1 {
                base.to_owned()
            } else {
                format!("{base}{counter}")
            };
            if !self.generated.contains(&candidate) && !(self.taken)(&candidate) {
                self.generated.insert(candidate.clone());
                return candidate;
            }
        }
    }
}

/// One named helper import.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Import {
    pub module: String,
    pub imported: String,
    pub local: String,
}

/// Helper imports requested while emitting, each once. They print in ascending `rank` (the
/// order an output mode fixes for its helpers), then in the order they were requested at that
/// rank: an import requested again at a lower rank moves there, as if requested only then.
#[derive(Clone, Debug, Default)]
pub struct Imports {
    entries: Vec<(u32, Import)>,
}

impl Imports {
    pub fn request(&mut self, rank: u32, module: &str, imported: &str, local: &str) {
        let known = self.entries.iter().position(|(_, import)| {
            import.module == module && import.imported == imported && import.local == local
        });
        match known {
            Some(index) if self.entries[index].0 > rank => {
                let (_, import) = self.entries.remove(index);
                self.entries.push((rank, import));
            }
            Some(_) => {}
            None => self.entries.push((
                rank,
                Import {
                    module: module.to_owned(),
                    imported: imported.to_owned(),
                    local: local.to_owned(),
                },
            )),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether a helper of this imported name was requested.
    pub fn contains(&self, imported: &str) -> bool {
        self.entries
            .iter()
            .any(|(_, import)| import.imported == imported)
    }

    /// The imports in print order.
    pub fn sorted(&self) -> Vec<&Import> {
        let mut entries: Vec<_> = self.entries.iter().collect();
        entries.sort_by_key(|(rank, _)| *rank);
        entries.into_iter().map(|(_, import)| import).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_skip_taken_candidates_and_count_per_base() {
        let taken = |name: &str| name == "_el$2";
        let mut names = Names::new(&taken);
        assert_eq!(names.fresh("_el$"), "_el$");
        assert_eq!(names.fresh("_tmpl$"), "_tmpl$");
        assert_eq!(names.fresh("_el$"), "_el$3");
        assert_eq!(names.fresh("_tmpl$"), "_tmpl$2");
    }

    #[test]
    fn imports_print_by_rank_then_first_request() {
        let mut imports = Imports::default();
        imports.request(5, "m", "insert", "_$insert");
        imports.request(0, "m", "template", "_$template");
        imports.request(9, "m", "For", "_$For");
        imports.request(9, "m", "Show", "_$Show");
        imports.request(0, "m", "template", "_$template");
        // Requested again at a lower rank: it moves there, after what was requested at it.
        imports.request(10, "m", "Dynamic", "_$Dynamic");
        imports.request(9, "m", "Dynamic", "_$Dynamic");
        let order: Vec<_> = imports
            .sorted()
            .iter()
            .map(|i| i.imported.as_str())
            .collect();
        assert_eq!(order, ["template", "insert", "For", "Show", "Dynamic"]);
    }
}
