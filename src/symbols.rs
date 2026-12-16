//! Maps every rendered item to its page and anchor, for intra-doc link resolution.
//!
//! rustdoc resolves `` [`Pool::checkout`] `` shorthand into an [`Item::links`] entry pointing at
//! an item id. This module records which page and anchor each id lands on, so those links can be
//! rewritten to real markdown links. Anything unresolvable is degraded to a plain code span by
//! the caller: a wrong or missing anchor would fail `mkdocs --strict` or 404 on a docs site.

use std::collections::{HashMap, HashSet};

use rustdoc_types::{Crate, Id, Item, ItemEnum, Module, StructKind, VariantKind};

use crate::config::{Config, Page};

/// A place a link can point: the page's file name without its extension, and an anchor on it.
type Target = (String, String);

/// Page and anchor for every item rendered on any page.
///
/// Methods, fields and variants map to their *parent* item's anchor: method headings repeat
/// across a page (`new`, `len`, ...) and mkdocs and Starlight deduplicate anchors with different
/// suffix schemes, so only the unique top-level anchors are safe link targets on both.
#[derive(Default)]
pub struct SymbolMap {
    /// (defining crate as rustdoc names it, e.g. `monty_pool`, item name) → target.
    named: HashMap<(String, String), Target>,
    /// Per rustdoc crate name: any id in a rendered subtree → its target.
    ids: HashMap<String, HashMap<Id, Target>>,
}

impl SymbolMap {
    /// Indexes the items of every page, and checks that a crate split over several pages has
    /// each of its public root items on one of them.
    ///
    /// # Arguments
    /// * `config` - the pages to index.
    /// * `crates` - the rustdoc JSON of each crate in `config`, by package name.
    pub fn build(config: &Config, crates: &HashMap<String, Crate>) -> Self {
        let mut map = Self::default();
        let mut placed: HashMap<&str, HashSet<Id>> = HashMap::new();
        let mut whole: HashSet<&str> = HashSet::new();
        for page in &config.pages {
            let crate_config = config.page_crate(page);
            let krate = &crates[&crate_config.name];
            let rustdoc_name = crate_config.rustdoc_name();
            let file = config.page_file(page);
            let placed = placed.entry(crate_config.name.as_str()).or_default();
            if page.items.is_none() && page.module.is_none() {
                whole.insert(crate_config.name.as_str());
            }
            if let Some(module) = &page.module {
                placed.insert(root_item(krate, module).id);
            }
            let mut taken = HashSet::new();
            for (name, item) in page_items(krate, page) {
                placed.insert(item.id);
                map.index_entry(&rustdoc_name, krate, &file, name, item, &mut taken);
            }
        }
        for crate_config in &config.crates {
            if whole.contains(crate_config.name.as_str()) {
                continue;
            }
            let krate = &crates[&crate_config.name];
            let placed = placed.get(crate_config.name.as_str());
            for (name, item) in module_entries(krate, root_module(krate)) {
                assert!(
                    placed.is_some_and(|ids| ids.contains(&item.id))
                        || crate_config.skip.contains(&name),
                    "`{}::{name}` is public but no page lists it: add it to a page's `items`, or to the crate's `skip`",
                    crate_config.name
                );
            }
        }
        map
    }

    /// Resolves a link target id found in `krate`'s JSON to a URL relative to the page
    /// `from_page`.
    pub fn resolve(&self, from_page: &str, krate: &Crate, id: Id) -> Option<String> {
        let (page, anchor) = self.target(krate, id)?;
        if page == from_page {
            Some(format!("#{anchor}"))
        } else {
            Some(format!("{page}.md#{anchor}"))
        }
    }

    fn target(&self, krate: &Crate, id: Id) -> Option<&Target> {
        let crate_name = krate.index[&krate.root].name.as_deref()?;
        if let Some(target) = self.ids.get(crate_name).and_then(|ids| ids.get(&id)) {
            return Some(target);
        }
        // not in this crate's index: look up the defining path of the external id and match it
        // against the items of another rendered crate. The item itself, then its parent, so
        // that members (`MontyNode::Repr`) land on the parent's anchor like same-crate ones do
        let summary = krate.paths.get(&id)?;
        let defining_crate = summary.path.first()?;
        summary
            .path
            .iter()
            .rev()
            .take(2)
            .find_map(|name| self.named.get(&(defining_crate.clone(), name.clone())))
    }

    /// Gives one rendered entry an anchor and maps its whole subtree (methods, fields,
    /// variants) to it, then does the same for the entries of a module, to the depth the
    /// renderer walks. Only page-unique anchors are recorded, see the struct docs.
    fn index_entry(
        &mut self,
        rustdoc_name: &str,
        krate: &Crate,
        file: &str,
        name: String,
        item: &Item,
        taken: &mut HashSet<String>,
    ) {
        let anchor = name.to_lowercase();
        if !taken.insert(anchor.clone()) {
            return; // a later duplicate would get a platform-specific suffix
        }
        let target = (file.to_owned(), anchor);
        self.named
            .insert((rustdoc_name.to_owned(), name), target.clone());
        index_subtree(
            krate,
            item,
            &target,
            self.ids.entry(rustdoc_name.to_owned()).or_default(),
        );
        if let ItemEnum::Module(nested) = &item.inner {
            for (child_name, child) in module_entries(krate, nested) {
                self.index_entry(rustdoc_name, krate, file, child_name, child, taken);
            }
        }
    }
}

/// The items a page renders as its sections, in order, under the names they are exported as.
pub fn page_items<'a>(krate: &'a Crate, page: &Page) -> Vec<(String, &'a Item)> {
    if let Some(names) = &page.items {
        return names
            .iter()
            .map(|name| (name.clone(), root_item(krate, name)))
            .collect();
    }
    let mut entries = module_entries(krate, page_module(krate, page));
    for ordered in &page.order {
        assert!(
            entries.iter().any(|(name, _)| name == ordered),
            "`order` names `{ordered}`, which is not an item of the page: update the list",
        );
    }
    let position = |name: &str| {
        page.order
            .iter()
            .position(|o| o == name)
            .unwrap_or(page.order.len())
    };
    entries.sort_by_key(|(name, _)| position(name));
    entries
}

/// The module whose `//!` docs and entries a whole-crate or `module` page shows.
pub fn page_module_item<'a>(krate: &'a Crate, page: &Page) -> &'a Item {
    match &page.module {
        Some(name) => root_item(krate, name),
        None => &krate.index[&krate.root],
    }
}

fn page_module<'a>(krate: &'a Crate, page: &Page) -> &'a Module {
    let item = page_module_item(krate, page);
    let ItemEnum::Module(module) = &item.inner else {
        panic!(
            "`{}` is not a module",
            item.name.as_deref().unwrap_or_default()
        )
    };
    module
}

/// The crate root as a module.
fn root_module(krate: &Crate) -> &Module {
    let ItemEnum::Module(module) = &krate.index[&krate.root].inner else {
        panic!("the crate root is not a module")
    };
    module
}

/// The root item exported as `name`.
fn root_item<'a>(krate: &'a Crate, name: &str) -> &'a Item {
    module_entries(krate, root_module(krate))
        .into_iter()
        .find_map(|(entry, item)| (entry == name).then_some(item))
        .unwrap_or_else(|| {
            panic!("`{name}` is not a public item of the crate root: update the config")
        })
}

/// A module's entries as (exported name, item) pairs, following `pub use` re-exports. Glob and
/// cross-crate re-exports are left out, see [`external_entries`].
pub fn module_entries<'a>(krate: &'a Crate, module: &Module) -> Vec<(String, &'a Item)> {
    module
        .items
        .iter()
        .filter_map(|id| resolve_entry(krate, *id))
        .collect()
}

/// Resolves one module entry to the (rendered name, target item) pair, following `pub use`
/// re-exports; `None` for glob or cross-crate re-exports.
fn resolve_entry(krate: &Crate, id: Id) -> Option<(String, &Item)> {
    let item = &krate.index[&id];
    match &item.inner {
        ItemEnum::Use(use_) => {
            let target = use_.id.filter(|_| !use_.is_glob)?;
            Some((use_.name.clone(), krate.index.get(&target)?))
        }
        _ => Some((item.name.clone()?, item)),
    }
}

/// The `pub use` entries of a page's module which re-export from another crate, as (name,
/// defining crate, id) triples. Empty for an `items` page.
pub fn external_entries(krate: &Crate, page: &Page) -> Vec<(String, Option<String>, Option<Id>)> {
    if page.items.is_some() {
        return Vec::new();
    }
    page_module(krate, page)
        .items
        .iter()
        .filter(|id| resolve_entry(krate, **id).is_none())
        .filter_map(|id| match &krate.index[id].inner {
            ItemEnum::Use(use_) => {
                let defining = use_.id.and_then(|id| krate.paths.get(&id));
                let source_crate = defining.and_then(|d| d.path.first().cloned());
                Some((use_.name.clone(), source_crate, use_.id))
            }
            _ => None,
        })
        .collect()
}

/// Maps `item` and everything rendered under it (impl methods, fields, variants, trait items)
/// to `target`.
fn index_subtree(krate: &Crate, item: &Item, target: &Target, ids: &mut HashMap<Id, Target>) {
    ids.insert(item.id, target.clone());
    let children: &[Id] = match &item.inner {
        ItemEnum::Struct(s) => {
            // fields anchor to the struct itself, like methods do
            let fields: &[Id] = match &s.kind {
                StructKind::Plain { fields, .. } => fields,
                StructKind::Tuple(_) | StructKind::Unit => &[],
            };
            for field in fields {
                ids.insert(*field, target.clone());
            }
            &s.impls
        }
        ItemEnum::Enum(e) => &e.variants,
        ItemEnum::Trait(t) => &t.items,
        ItemEnum::Impl(i) => &i.items,
        ItemEnum::Variant(v) => {
            // variant fields anchor to the enum, like struct fields do
            let fields: Vec<Id> = match &v.kind {
                VariantKind::Struct { fields, .. } => fields.clone(),
                VariantKind::Tuple(fields) => fields.iter().flatten().copied().collect(),
                VariantKind::Plain => Vec::new(),
            };
            for field in fields {
                ids.insert(field, target.clone());
            }
            &[]
        }
        ItemEnum::Union(_) => &[],
        _ => return,
    };
    // enums also carry impls alongside variants
    if let ItemEnum::Enum(e) = &item.inner {
        for impl_id in &e.impls {
            if let Some(impl_item) = krate.index.get(impl_id) {
                index_subtree(krate, impl_item, target, ids);
            }
        }
    }
    for child_id in children {
        if let Some(child) = krate.index.get(child_id) {
            index_subtree(krate, child, target, ids);
        }
    }
}
