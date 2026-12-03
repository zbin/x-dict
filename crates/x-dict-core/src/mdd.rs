//! MDD resource reading with stable multi-volume lookup.

use std::{error::Error, fmt, path::PathBuf};

use rust_mdict::Mdd;
use x_dict_domain::ResourceRef;

/// Metadata for one opened MDD volume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MddVolumeInfo {
    /// Path of the volume on disk.
    pub path: PathBuf,
    /// Number of indexed resources in this volume.
    pub resource_count: usize,
}

/// Resource metadata returned without reading resource bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MddResourceInfo {
    /// Canonical, relative resource key.
    pub key: ResourceRef,
    /// Lowercase extension reported by the MDD parser.
    pub extension: String,
    /// MIME type inferred by the MDD parser.
    pub mime_type: String,
    /// Zero-based volume that contains the resource.
    pub volume_index: usize,
    /// Path of the volume that contains the resource.
    pub volume_path: PathBuf,
}

/// Failure while opening or reading an MDD volume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MddResourceError {
    /// No indexed volume contains the requested key.
    NotFound {
        /// Canonical resource key that was requested.
        key: String,
    },
    /// A volume could not be opened or returned resource data.
    Volume {
        /// Volume path involved in the failure.
        path: PathBuf,
        /// Underlying parser or filesystem message.
        message: String,
    },
    /// Opening was requested without any volume paths.
    EmptyVolumes,
    /// A path does not have an `.mdd` extension.
    NotMdd {
        /// Rejected path.
        path: PathBuf,
    },
}

impl fmt::Display for MddResourceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound { key } => write!(formatter, "resource not found: {key}"),
            Self::Volume { path, message } => {
                write!(formatter, "failed to read MDD {}: {message}", path.display())
            }
            Self::EmptyVolumes => formatter.write_str("no MDD volumes were supplied"),
            Self::NotMdd { path } => write!(formatter, "not an .mdd file: {}", path.display()),
        }
    }
}

impl Error for MddResourceError {}

/// An opened MDD file set, read in stable volume order.
///
/// The parser reads the index while opening and reads resource bytes only when
/// [`Self::read_resource`] or [`Self::get_resource_info`] is called. Resource
/// keys are exposed canonically without the leading slash used by many MDDs.
pub struct MddDictionary {
    volumes: Vec<MddVolume>,
}

impl fmt::Debug for MddDictionary {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("MddDictionary").field("volumes", &self.volumes()).finish()
    }
}
struct MddVolume {
    path: PathBuf,
    parser: Mdd,
    resource_count: usize,
}

impl MddDictionary {
    /// Opens MDD volumes in the supplied lookup order.
    pub fn open_volumes<I>(paths: I) -> Result<Self, MddResourceError>
    where
        I: IntoIterator<Item = PathBuf>,
    {
        let paths = paths.into_iter().collect::<Vec<_>>();
        if paths.is_empty() {
            return Err(MddResourceError::EmptyVolumes);
        }
        let mut volumes = Vec::with_capacity(paths.len());
        for path in paths {
            if path.extension().and_then(|extension| extension.to_str()) != Some("mdd") {
                return Err(MddResourceError::NotMdd { path });
            }
            let parser = Mdd::new(&path).map_err(|source| MddResourceError::Volume {
                path: path.clone(),
                message: source.to_string(),
            })?;
            let resource_count = parser.resource_count();
            volumes.push(MddVolume { path, parser, resource_count });
        }
        Ok(Self { volumes })
    }

    /// Returns paths and indexed resource counts in lookup order.
    pub fn volumes(&self) -> Vec<MddVolumeInfo> {
        self.volumes
            .iter()
            .map(|volume| MddVolumeInfo {
                path: volume.path.clone(),
                resource_count: volume.resource_count,
            })
            .collect()
    }

    /// Returns the number of associated MDD volumes.
    pub fn volume_count(&self) -> usize {
        self.volumes.len()
    }

    /// Returns the total indexed resource count across all volumes.
    pub fn resource_count(&self) -> usize {
        self.volumes.iter().map(|volume| volume.resource_count).sum()
    }

    /// Reads a resource by canonical key, scanning volumes in order.
    pub fn read_resource(&mut self, key: &ResourceRef) -> Result<Vec<u8>, MddResourceError> {
        let key_text = key.as_str();
        for volume in &mut self.volumes {
            for candidate in resource_key_candidates(key_text) {
                if let Some(bytes) = volume.parser.locate_raw(&candidate) {
                    return Ok(bytes);
                }
            }
        }
        Err(MddResourceError::NotFound { key: key_text.to_owned() })
    }

    /// Returns metadata for a resource, scanning volumes in order without
    /// loading its bytes.
    pub fn get_resource_info(&self, key: &ResourceRef) -> Result<MddResourceInfo, MddResourceError> {
        let key_text = key.as_str();
        for (volume_index, volume) in self.volumes.iter().enumerate() {
            for candidate in resource_key_candidates(key_text) {
                if let Some(info) = volume.parser.get_resource_info(&candidate) {
                    let canonical_key = canonicalize_stored_key(&info.key).unwrap_or_else(|| key.clone());
                    return Ok(MddResourceInfo {
                        key: canonical_key,
                        extension: info.extension,
                        mime_type: info.mime_type,
                        volume_index,
                        volume_path: volume.path.clone(),
                    });
                }
            }
        }
        Err(MddResourceError::NotFound { key: key_text.to_owned() })
    }
}

fn resource_key_candidates(key: &str) -> [String; 3] {
    [key.to_owned(), format!("/{key}"), format!("\\{key}")]
}


fn canonicalize_stored_key(key: &str) -> Option<ResourceRef> {
    let key = key.trim_start_matches(['/', '\\']);
    ResourceRef::new(key.replace('\\', "/")).ok()
}

#[cfg(test)]
mod tests {
    use super::resource_key_candidates;

    #[test]
    fn canonical_keys_try_storage_prefix_forms() {
        assert_eq!(resource_key_candidates("img/icon.png"), [
            "img/icon.png", "/img/icon.png", "\\img/icon.png"
        ]);
    }
}
