//! Inspect one or more MDD volumes and read a resource.
//!
//! Usage:
//!
//! ```text
//! cargo run -p x-dict-core --example inspect_mdd -- \
//!   /path/to/dictionary.mdd /path/to/dictionary.1.mdd -- resource.png
//! cargo run -p x-dict-core --example inspect_mdd -- \
//!   /path/to/dictionary.mdd --first
//! ```
//!
//! No dictionary data is included in this crate.

use std::env;

use rust_mdict::Mdd;
use x_dict_core::MddDictionary;
use x_dict_domain::ResourceRef;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut paths = Vec::new();
    let mut key = None;
    let mut first = false;
    let mut after_separator = false;

    for argument in env::args().skip(1) {
        if argument == "--" {
            after_separator = true;
        } else if argument == "--first" {
            first = true;
        } else if after_separator {
            if key.replace(argument).is_some() {
                return Err("usage: inspect_mdd PATH... -- RESOURCE_KEY".into());
            }
        } else {
            paths.push(argument.into());
        }
    }

    if paths.is_empty() || (key.is_none() && !first) || (key.is_some() && first) {
        return Err("usage: inspect_mdd PATH... -- RESOURCE_KEY or PATH --first".into());
    }

    let mut dictionary = MddDictionary::open_volumes(paths.clone())?;
    println!("volumes={}", dictionary.volume_count());
    println!("resources={}", dictionary.resource_count());
    for (index, volume) in dictionary.volumes().iter().enumerate() {
        println!("volume[{index}]={} resources={}", volume.path.display(), volume.resource_count);
    }

    let key = match key {
        Some(key) => key,
        None => {
            let parser = Mdd::new(&paths[0])?;
            parser
                .resource_keys()
                .first()
                .map(|key| key.trim_start_matches(['/', '\\']).replace('\\', "/"))
                .ok_or("first MDD volume has no resources")?
        }
    };
    let resource = ResourceRef::new(key)?;
    let info = dictionary.get_resource_info(&resource)?;
    let bytes = dictionary.read_resource(&resource)?;
    println!("key={}", info.key);
    println!("volume_index={}", info.volume_index);
    println!("mime={}", info.mime_type);
    println!("bytes={}", bytes.len());
    Ok(())
}
