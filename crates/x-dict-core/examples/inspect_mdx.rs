//! Inspect an MDX header and optionally perform one lookup.
//!
//! Run against a user-owned dictionary, for example:
//!
//! ```text
//! cargo run -p x-dict-core --example inspect_mdx -- /path/to/dictionary.mdx hello
//! ```
//!
//! No dictionary data is included in this crate.

use std::env;

use x_dict_core::MdxDictionary;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let path = args.next().ok_or("usage: inspect_mdx PATH [KEY]")?;
    let key = args.next();
    let mut dictionary = MdxDictionary::open(path)?;

    println!("path={}", dictionary.path().display());
    println!("keys={}", dictionary.key_count());
    println!("engine={:?}", dictionary.header().engine_version);
    println!("encoding={:?}", dictionary.header().encoding);
    println!("format={:?}", dictionary.header().format);
    println!("encryption={:?}", dictionary.header().encryption);
    if let Some(key) = key {
        match dictionary.lookup(&key) {
            Some(entry) => println!("lookup={} html_bytes={}", entry.headword, entry.html.len()),
            None => println!("lookup={key} not found or unreadable"),
        }
    }
    Ok(())
}
