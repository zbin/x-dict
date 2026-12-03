//! Inspect an MDX header and optionally perform one lookup.
//!
//! Run against a user-owned dictionary, for example:
//!
//! ```text
//! cargo run -p x-dict-core --example inspect_mdx -- /path/to/dictionary.mdx hello --html-preview 4096
//! ```
//!
//! `--html-preview BYTES` writes at most the requested UTF-8-safe prefix of a
//! local record to stdout for profile investigation. No dictionary data is
//! included in this crate.

use std::env;

use x_dict_core::MdxDictionary;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let path = args.next().ok_or("usage: inspect_mdx PATH [KEY] [--html-preview BYTES]")?;
    let key = args.next().filter(|argument| argument != "--html-preview");
    let mut html_preview = None;
    let remaining = args.collect::<Vec<_>>();
    let mut index = 0;
    while index < remaining.len() {
        match remaining[index].as_str() {
            "--html-preview" => {
                let bytes = remaining.get(index + 1).ok_or("--html-preview requires BYTES")?.parse::<usize>()?;
                html_preview = Some(bytes);
                index += 2;
            }
            unknown => return Err(format!("unknown option: {unknown}").into()),
        }
    }
    if html_preview.is_some() && key.is_none() {
        return Err("--html-preview requires KEY".into());
    }
    let mut dictionary = MdxDictionary::open(path)?;

    println!("path={}", dictionary.path().display());
    println!("keys={}", dictionary.key_count());
    println!("engine={:?}", dictionary.header().engine_version);
    println!("encoding={:?}", dictionary.header().encoding);
    println!("format={:?}", dictionary.header().format);
    println!("encryption={:?}", dictionary.header().encryption);
    if let Some(key) = key {
        match dictionary.lookup(&key) {
            Some(entry) => {
                println!("lookup={} html_bytes={}", entry.headword, entry.html.len());
                if let Some(limit) = html_preview {
                    let mut end = entry.html.len().min(limit);
                    while end > 0 && !entry.html.is_char_boundary(end) { end -= 1; }
                    println!("--- html-preview ---\n{}\n--- end-html-preview ---", &entry.html[..end]);
                }
            }
            None => println!("lookup={key} not found or unreadable"),
        }
    }
    Ok(())
}
