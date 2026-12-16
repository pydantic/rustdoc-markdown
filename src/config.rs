//! The configuration file, which says what to document and how to split it into pages.

use std::path::PathBuf;

use serde::Deserialize;

/// The whole of a `rustdoc-markdown.toml`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Directory the pages are written to, relative to the config file.
    pub out_dir: PathBuf,
    /// Named in the comment at the top of each page as what generated it, such as
    /// `make generate-api-docs`.
    #[serde(default = "default_generated_by")]
    pub generated_by: String,
    /// The crates to document.
    #[serde(rename = "crate")]
    pub crates: Vec<CrateConfig>,
    /// The pages to write, in any order.
    #[serde(rename = "page")]
    pub pages: Vec<Page>,
}

fn default_generated_by() -> String {
    "rustdoc-markdown".to_owned()
}

/// One crate to run rustdoc on.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrateConfig {
    /// The package name, as passed to `cargo rustdoc -p`.
    pub name: String,
    /// Cargo features enabled when documenting, so that feature-gated public items appear.
    #[serde(default)]
    pub features: Vec<String>,
    /// Public root items left out on purpose. Only read when the crate is split over several
    /// pages, where a root item that no page lists is otherwise an error.
    #[serde(default)]
    pub skip: Vec<String>,
}

impl CrateConfig {
    /// The crate's name as rustdoc spells it, `monty_pool` for `monty-pool`.
    pub fn rustdoc_name(&self) -> String {
        self.name.replace('-', "_")
    }
}

/// One page of the reference.
///
/// With neither `items` nor `module` the page documents the whole crate: every root item, with
/// public modules nested under their own headings. A crate with a lot in it reads better split
/// over several pages, each listing `items` of the crate root or taking one `module`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    /// The crate the page documents. May be left out when the config has one crate.
    #[serde(rename = "crate")]
    pub crate_name: Option<String>,
    /// File name without its extension. Defaults to the crate's name.
    pub file: Option<String>,
    /// The page's title and top heading. Defaults to the file name.
    pub title: Option<String>,
    /// Markdown shown under the heading. Crate docs are often a README, with badges and install
    /// instructions that do not belong in a reference, so a page opens with this instead.
    pub intro: String,
    /// Whether to show the `//!` docs of the crate, or of `module`, after the intro.
    #[serde(default)]
    pub docs: bool,
    /// Root items to document, in reading order. A name that is not a root item is an error.
    pub items: Option<Vec<String>>,
    /// A public module of the crate root to document, its items as the page's sections.
    pub module: Option<String>,
    /// Names that come first, in this order, on a whole-crate or `module` page. The rest keep
    /// source order. A name that is not there is an error, which catches a rename.
    #[serde(default)]
    pub order: Vec<String>,
}

impl Config {
    /// Parses a config and checks what can be checked without the crates' rustdoc JSON.
    pub fn parse(text: &str) -> Result<Self, String> {
        let config: Self = toml::from_str(text).map_err(|err| err.to_string())?;
        if config.crates.is_empty() {
            return Err("no [[crate]] to document".to_owned());
        }
        let mut files = Vec::new();
        for page in &config.pages {
            let file = config.page_file(page);
            if page.crate_name.is_none() && config.crates.len() != 1 {
                return Err(format!(
                    "page `{file}` needs `crate`, there is more than one [[crate]]"
                ));
            }
            if let Some(name) = &page.crate_name
                && !config.crates.iter().any(|c| &c.name == name)
            {
                return Err(format!(
                    "page `{file}` is for `{name}`, which is not a [[crate]]"
                ));
            }
            if page.items.is_some() && page.module.is_some() {
                return Err(format!("page `{file}` has both `items` and `module`"));
            }
            if page.items.is_some() && !page.order.is_empty() {
                return Err(format!(
                    "page `{file}` has `order`, but `items` is already ordered"
                ));
            }
            if page.items.is_some() && page.docs {
                return Err(format!(
                    "page `{file}` has `docs`, which needs a whole crate or a `module`"
                ));
            }
            if files.contains(&file) {
                return Err(format!("two pages are written to `{file}.md`"));
            }
            files.push(file);
        }
        Ok(config)
    }

    /// The crate a page documents.
    pub fn page_crate(&self, page: &Page) -> &CrateConfig {
        match &page.crate_name {
            Some(name) => self
                .crates
                .iter()
                .find(|c| &c.name == name)
                .unwrap_or_else(|| panic!("`{name}` is not a [[crate]]")),
            None => &self.crates[0],
        }
    }

    /// A page's file name without its extension.
    pub fn page_file(&self, page: &Page) -> String {
        match (&page.file, &page.crate_name) {
            (Some(file), _) => file.clone(),
            (None, Some(name)) => name.clone(),
            (None, None) => self.crates[0].name.clone(),
        }
    }

    /// A page's title.
    pub fn page_title(&self, page: &Page) -> String {
        page.title.clone().unwrap_or_else(|| self.page_file(page))
    }
}
