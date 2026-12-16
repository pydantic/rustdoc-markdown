//! Generates the markdown API reference a `rustdoc-markdown.toml` describes.
//!
//! Each crate in the config is documented by the pinned nightly rustdoc's JSON output, and each
//! page is rendered from it to one markdown file. The pages are written for mkdocs and for
//! Starlight, so they keep `<` and `{` inside fences or backticks and contain no broken links.

use std::{
    collections::HashMap,
    env, fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

use rustdoc_markdown::{
    NIGHTLY,
    config::{Config, CrateConfig},
    render::render_page,
    symbols::SymbolMap,
};
use rustdoc_types::{Crate, FORMAT_VERSION};

const USAGE: &str = "\
Usage: rustdoc-markdown [--config <path>] [--toolchain]

  --config <path>  the config file, `rustdoc-markdown.toml` by default. Cargo is run in its
                   directory, and `out_dir` is relative to it
  --toolchain      print the nightly toolchain the generation needs, and exit
";

fn main() -> ExitCode {
    let mut config_path = PathBuf::from("rustdoc-markdown.toml");
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--toolchain" => {
                println!("{NIGHTLY}");
                return ExitCode::SUCCESS;
            }
            "--config" => match args.next() {
                Some(path) => config_path = PathBuf::from(path),
                None => return usage_error("--config needs a path"),
            },
            "-h" | "--help" => {
                print!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            other => return usage_error(&format!("unexpected argument `{other}`")),
        }
    }
    let text = match fs::read_to_string(&config_path) {
        Ok(text) => text,
        Err(err) => {
            return usage_error(&format!("failed to read {}: {err}", config_path.display()));
        }
    };
    let config = match Config::parse(&text) {
        Ok(config) => config,
        Err(err) => return usage_error(&format!("{}: {err}", config_path.display())),
    };
    let root = match config_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let doc_dir = target_directory(&root).join("doc");
    let crates: HashMap<String, Crate> = config
        .crates
        .iter()
        .map(|krate| (krate.name.clone(), load_crate(&root, &doc_dir, krate)))
        .collect();
    let symbols = SymbolMap::build(&config, &crates);
    let out_dir = root.join(&config.out_dir);
    fs::create_dir_all(&out_dir).expect("failed to create the output directory");
    for page in &config.pages {
        let krate = &crates[&config.page_crate(page).name];
        let out_path = out_dir.join(format!("{}.md", config.page_file(page)));
        fs::write(&out_path, render_page(&config, page, krate, &symbols))
            .expect("failed to write a page");
        println!("generated {}", out_path.display());
    }
    ExitCode::SUCCESS
}

fn usage_error(message: &str) -> ExitCode {
    eprintln!("error: {message}\n\n{USAGE}");
    ExitCode::from(2)
}

/// Documents a crate with the pinned nightly rustdoc and parses the JSON it writes under
/// `doc_dir`.
fn load_crate(root: &Path, doc_dir: &Path, krate: &CrateConfig) -> Crate {
    let name = &krate.name;
    let mut command = Command::new("cargo");
    command
        .arg(format!("+{NIGHTLY}"))
        .args(["rustdoc", "-p", name, "--lib"]);
    if !krate.features.is_empty() {
        command.arg("--features").arg(krate.features.join(","));
    }
    let status = command
        .args(["--", "--output-format", "json", "-Z", "unstable-options"])
        .current_dir(root)
        .status()
        .expect("failed to run cargo, is rustup on PATH?");
    assert!(
        status.success(),
        "cargo +{NIGHTLY} rustdoc -p {name} failed; if the toolchain is missing, install it with \
         `rustup toolchain install {NIGHTLY} --profile minimal`"
    );
    let json_path = doc_dir.join(format!("{}.json", krate.rustdoc_name()));
    let raw = fs::read_to_string(&json_path)
        .unwrap_or_else(|err| panic!("failed to read {}: {err}", json_path.display()));
    let value: serde_json::Value =
        serde_json::from_str(&raw).expect("rustdoc JSON is not valid JSON");
    let format_version = value
        .get("format_version")
        .and_then(serde_json::Value::as_u64);
    assert_eq!(
        format_version,
        Some(u64::from(FORMAT_VERSION)),
        "rustdoc JSON format version mismatch for {name}: {NIGHTLY} should produce format \
         {FORMAT_VERSION} (the pinned rustdoc-types); bump the nightly pin and rustdoc-types together"
    );
    serde_json::from_value(value).expect("failed to deserialize rustdoc JSON")
}

/// The target directory as cargo resolves it, honouring `CARGO_TARGET_DIR` and `.cargo/config`
/// overrides instead of assuming `<root>/target`.
fn target_directory(root: &Path) -> PathBuf {
    let output = Command::new("cargo")
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .current_dir(root)
        .output()
        .expect("failed to run cargo metadata");
    assert!(output.status.success(), "cargo metadata failed");
    let metadata: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("cargo metadata is not valid JSON");
    let target = metadata["target_directory"]
        .as_str()
        .expect("cargo metadata has no target_directory");
    PathBuf::from(target)
}
