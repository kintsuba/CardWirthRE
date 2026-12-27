use roxmltree::Node;
use serde::{Deserialize, Serialize};

const CHANNELS: usize = 2;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
    Bgm,
    Sound,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct Playback {
    pub(crate) path: String,
    volume: i32,
    loopcount: i32,
    channel: i32,
    fadein: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    data_base64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    extension: Option<String>,
}

impl Playback {
    pub(crate) fn read(node: Option<Node<'_, '_>>, path: &str, kind: Kind) -> Result<Self, String> {
        let attribute = |name, default| {
            node.and_then(|node| node.attribute(name))
                .filter(|value| !value.is_empty())
                .map_or(Ok(default), |value| crate::wsn::number(value.trim(), name))
        };
        let path = path.replace('\\', "/");
        let external = path.starts_with('/') || path.as_bytes().get(1) == Some(&b':');
        let mut depth = 0;
        let escapes = path.split('/').any(|part| {
            match part {
                "" | "." => {}
                ".." => depth -= 1,
                _ => depth += 1,
            }
            depth < 0
        });
        Ok(Self {
            path: if external || escapes {
                String::new()
            } else {
                path
            },
            volume: attribute("volume", 100)?,
            loopcount: attribute(
                "loopcount",
                match kind {
                    Kind::Bgm => 0,
                    Kind::Sound => 1,
                },
            )?,
            channel: attribute("channel", 0)?,
            fadein: attribute("fadein", 0)?,
            data_base64: None,
            extension: None,
        })
    }

    pub(crate) fn has_material(&self) -> bool { self.data_base64.is_some() }

    pub(crate) fn index(&self) -> Option<usize> {
        usize::try_from(self.channel)
            .ok()
            .filter(|&index| index < CHANNELS)
    }

    pub(crate) fn bgm(path: &str, index: usize) -> Self {
        Self {
            path: path.to_owned(),
            volume: 100,
            loopcount: 0,
            channel: index as i32,
            fadein: 0,
            data_base64: None,
            extension: None,
        }
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub(crate) struct Music([Option<Playback>; CHANNELS]);

impl Music {
    pub(crate) fn on_channel(&self, index: usize) -> Playback {
        self.0[index]
            .clone()
            .unwrap_or_else(|| Playback::bgm("", index))
    }

    pub(crate) fn tracks(&self) -> impl Iterator<Item = &Playback> {
        self.0.iter().flatten()
    }
}

#[derive(Clone, Serialize)]
pub(crate) struct Audio {
    kind: Kind,
    #[serde(flatten)]
    pub(crate) playback: Playback,
}

impl Audio {
    pub(crate) fn is_bgm(&self) -> bool { matches!(self.kind, Kind::Bgm) }
    pub(crate) fn bgm(playback: Playback) -> Self {
        Self {
            kind: Kind::Bgm,
            playback,
        }
    }

    pub(crate) fn sound(path: &str) -> Self {
        Self {
            kind: Kind::Sound,
            playback: Playback {
                path: path.to_owned(),
                volume: 100,
                loopcount: 1,
                channel: 0,
                fadein: 0,
                data_base64: None,
                extension: None,
            },
        }
    }

    pub(crate) fn read(node: Node<'_, '_>, kind: Kind) -> Result<Self, String> {
        let playback = Playback::read(Some(node), node.attribute("path").unwrap_or(""), kind)?;
        Ok(Self { kind, playback })
    }

    pub(crate) fn with_material(&self, materials: &crate::event::owned_materials::MaterialSet) -> Option<Self> {
        let path = &self.playback.path;
        if path.is_empty() || path.rsplit('/').next().is_some_and(|p| p.eq_ignore_ascii_case("DefReset.mid")) {
            return Some(self.clone());
        }
        let kind = match self.kind {
            Kind::Bgm => crate::material::MaterialKind::Music,
            Kind::Sound => crate::material::MaterialKind::Sound,
        };
        let bytes = match materials.get(path) {
            Some(bytes) => bytes.to_vec(),
            None => crate::material::read_shared(path, kind, 8 * 1024 * 1024).ok().flatten()?,
        };
        let mut audio = self.clone();
        audio.playback.extension = path.rsplit_once('.').map(|(_,ext)| ext.to_ascii_lowercase());
        audio.playback.data_base64 = Some(crate::material::encode_base64(&bytes));
        Some(audio)
    }

    pub(crate) fn bgm_channel(&self) -> Option<usize> {
        match self.kind {
            Kind::Bgm => self.playback.index(),
            Kind::Sound => None,
        }
    }

    pub(crate) fn emit(
        &self,
        music: &mut Music,
        bgm: &mut Vec<String>,
        sounds: &mut Vec<String>,
        audio: &mut Vec<Self>,
    ) {
        let Some(index) = self.playback.index() else {
            return;
        };
        let path = &self.playback.path;
        match self.kind {
            Kind::Bgm => {
                let mut active = if path.is_empty() {
                    Playback::bgm("", index)
                } else {
                    self.playback.clone()
                };
                active.fadein = 0;
                music.0[index] = Some(active);
                if index == 0 {
                    bgm.push(path.clone());
                }
            }
            Kind::Sound => {
                if path.is_empty() {
                    return;
                }
                if index == 0 {
                    sounds.push(path.clone());
                }
            }
        }
        audio.push(self.clone());
    }
}
