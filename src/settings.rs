use std::{fs, path::Path};

use serde::Deserialize;
use toml_edit::{DocumentMut, Item, Value, de::from_document};
use vulkano_compute::Result;

const PATH: &str = "settings.toml";

#[derive(Clone, Copy, Deserialize)]
pub(crate) struct EngineSettings {
    pub max_steps: u32,
    pub max_distance: f32,
}

#[derive(Clone, Copy, Deserialize)]
pub(crate) struct ShaderSettings {
    pub cube_size: f32,
    pub relief_depth: f32,
    pub pixel_size: u32,
}

#[derive(Deserialize)]
pub(crate) struct SceneSettings {
    pub textures: Vec<String>,
}

#[derive(Deserialize)]
struct ConfigFile {
    engine: EngineSettings,
    shader: ShaderSettings,
    scene: SceneSettings,
}

pub(crate) struct Settings {
    pub engine: EngineSettings,
    pub shader: ShaderSettings,
    pub scene: SceneSettings,
    document: DocumentMut,
}

impl Settings {
    pub fn load() -> Result<Self> {
        Self::parse(fs::read_to_string(PATH)?.parse()?)
    }

    fn parse(document: DocumentMut) -> Result<Self> {
        let ConfigFile {
            engine,
            shader,
            scene,
        } = from_document(document.clone())?;
        if engine.max_steps == 0 {
            return Err("Max steps must be positive".into());
        }
        if !engine.max_distance.is_finite() || engine.max_distance <= 0.0 {
            return Err("Max distance must be positive and finite".into());
        }
        if !shader.cube_size.is_finite() || shader.cube_size <= 0.0 {
            return Err("Cube size must be positive and finite".into());
        }
        if shader.relief_depth < 0.0 || !(shader.relief_depth / shader.cube_size).is_finite() {
            return Err("Relief depth must be nonnegative and finite relative to cube size".into());
        }
        if shader.pixel_size == 0 {
            return Err("Pixel size must be positive".into());
        }
        Ok(Self {
            engine,
            shader,
            scene,
            document,
        })
    }

    pub fn value(&self, section: &str, key: &str) -> String {
        let mut value = self.document[section][key].as_value().unwrap().clone();
        value.decor_mut().clear();
        value.to_string()
    }

    pub fn edit(&mut self, section: &str, key: &str, input: &str) -> Result<()> {
        let mut doc: DocumentMut = fs::read_to_string(PATH)?.parse()?;
        let mut value: Value = input.parse()?;
        let table = doc
            .get_mut(section)
            .and_then(Item::as_table_like_mut)
            .ok_or_else(|| format!("Missing settings table {section}"))?;
        if let Some(old) = table.get(key).and_then(Item::as_value) {
            *value.decor_mut() = old.decor().clone();
        }
        table.insert(key, Item::Value(value));
        let updated = Self::parse(doc)?;
        let temporary = Path::new(PATH).with_extension(format!("{}.tmp", std::process::id()));
        if let Err(error) = fs::write(&temporary, updated.document.to_string())
            .and_then(|()| fs::rename(&temporary, PATH))
        {
            let _ = fs::remove_file(temporary);
            return Err(error.into());
        }
        self.update_live(updated);
        Ok(())
    }

    pub fn reload(&mut self) -> Result<()> {
        self.update_live(Self::load()?);
        Ok(())
    }

    fn update_live(&mut self, updated: Self) {
        self.engine = updated.engine;
        self.shader = updated.shader;
        self.document = updated.document;
    }
}
