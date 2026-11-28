//! 小镇文化：从反复发生的事里积累的共同规范与故事。开关关闭时不读写。
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CultureStory {
    pub text: String,
    #[serde(default)]
    pub at: f64,
    #[serde(default)]
    pub actors: Vec<String>,
}

fn deserialize_stories<'de, D>(deserializer: D) -> Result<Vec<CultureStory>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Compat {
        Story(CultureStory),
        Text(String),
    }
    let raw = Vec::<Compat>::deserialize(deserializer)?;
    Ok(raw
        .into_iter()
        .map(|item| match item {
            Compat::Story(story) => story,
            Compat::Text(text) => CultureStory {
                text,
                at: 0.0,
                actors: vec![],
            },
        })
        .collect())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Culture {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub norms: BTreeMap<String, f64>,
    #[serde(
        default,
        deserialize_with = "deserialize_stories",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub stories: Vec<CultureStory>,
}

impl crate::World {
    pub fn record_culture(&mut self, norm: &str, amount: f64, story: Option<String>) {
        self.record_culture_with_actors(norm, amount, story, Vec::new());
    }

    pub fn record_culture_with_actors(
        &mut self,
        norm: &str,
        amount: f64,
        story: Option<String>,
        actors: Vec<String>,
    ) {
        if !self.features.culture {
            return;
        }
        let value = self.culture.norms.entry(norm.into()).or_default();
        *value = (*value + amount).clamp(0.0, 100.0);
        if let Some(text) = story {
            let at = self.minutes;
            self.culture.stories.push(CultureStory {
                text: text.clone(),
                at,
                actors,
            });
            if self.culture.stories.len() > 20 {
                self.culture.stories.remove(0);
            }
            self.log(
                protocol::EventInfo {
                    event_kind: Some(protocol::PublicEventKind::Culture),
                    ..Default::default()
                },
                "小镇里传开了一件事".into(),
            );
        }
    }

    pub fn culture_view(&self) -> Option<protocol::CultureView> {
        if !self.features.culture
            || self.culture.norms.is_empty() && self.culture.stories.is_empty()
        {
            return None;
        }
        let mut norms: Vec<_> = self
            .culture
            .norms
            .iter()
            .map(|(name, weight)| protocol::CultureNormView {
                name: name.clone(),
                weight: *weight,
            })
            .collect();
        norms.sort_by(|a, b| b.weight.total_cmp(&a.weight));
        norms.truncate(8);
        let stories = self
            .culture
            .stories
            .iter()
            .rev()
            .take(5)
            .map(|story| protocol::CultureStoryView {
                text: story.text.clone(),
                at: story.at,
                actors: story.actors.clone(),
            })
            .collect();
        Some(protocol::CultureView { norms, stories })
    }
}
