use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub enum Engine {
    #[default]
    #[serde(rename = "llama-server")]
    Llama,
    Strata,
}

pub const STRATA_REPO: &str = "strata-engine/Qwen4-35B-A3B-Strata";
pub const PLE_Q4: &str = "Qwen4-35B-A3B-PLE-Q4.gguf";
pub const PLE_Q8: &str = "Qwen4-35B-A3B-PLE-Q8_0.gguf";

pub fn is_ple(name: &str) -> bool {
    name.to_ascii_lowercase().contains("-ple-")
}

impl Engine {
    pub fn accepts(self, path: &Path) -> bool {
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            return false;
        };
        let lower = name.to_ascii_lowercase();
        match self {
            Self::Llama => {
                lower.ends_with(".gguf")
                    && !lower.contains("mmproj")
                    && !is_ple(name)
                    && crate::hub::shard(name).is_none_or(|(_, index, _)| index == 1)
            }
            Self::Strata => matches!(
                lower.as_str(),
                "qwen4-35b-a3b-compact.strata"
                    | "qwen4-35b-a3b-compact-abliterated.strata"
                    | "qwen4-35b-a3b-balanced.strata"
                    | "qwen4-35b-a3b-ultra.strata"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strata_accepts_compact_abliterated_without_accepting_other_components() {
        assert!(Engine::Strata.accepts(Path::new("Qwen4-35B-A3B-Compact-abliterated.strata")));
        assert!(!Engine::Strata.accepts(Path::new("Qwen4-35B-A3B-MTP.strata")));
        assert!(!Engine::Strata.accepts(Path::new("Qwen4-35B-A3B-Balanced-v3-abliterated.strata")));
        assert!(!Engine::Llama.accepts(Path::new("Qwen4-35B-A3B-Compact-abliterated.strata")));
    }
}
