use serde::{Deserialize, Serialize};

use crate::math::Transform3;

/// Minimal scene graph for a future project format. Prototype 001 uses one character.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SceneNode {
    pub name: String,
    pub transform: Transform3,
    pub character_name: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SceneInstance {
    pub format_version: u32,
    pub name: String,
    pub nodes: Vec<SceneNode>,
}

impl SceneInstance {
    pub fn single_character(name: &str, character_name: &str) -> Self {
        Self {
            format_version: crate::DATA_FORMAT_VERSION,
            name: name.into(),
            nodes: vec![SceneNode {
                name: character_name.into(),
                transform: Transform3::IDENTITY,
                character_name: Some(character_name.into()),
            }],
        }
    }
}
