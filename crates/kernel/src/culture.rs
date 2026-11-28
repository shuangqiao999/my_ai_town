//! 小镇文化：从反复发生的事里积累的共同规范。开关关闭时不读写。
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Culture {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub norms: BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stories: Vec<String>,
}

impl crate::World {
    pub fn record_culture(&mut self, norm: &str, amount: f64, story: Option<String>) {
        if !self.features.culture {
            return;
        }
        let value = self.culture.norms.entry(norm.into()).or_default();
        *value = (*value + amount).clamp(0.0, 100.0);
        if let Some(story) = story {
            self.culture.stories.push(story);
            if self.culture.stories.len() > 20 {
                self.culture.stories.remove(0);
            }
        }
    }

    pub fn culture_view(&self) -> Option<protocol::CultureView> {
        if !self.features.culture || self.culture.norms.is_empty() {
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
        Some(protocol::CultureView {
            norms,
            stories: self.culture.stories.iter().rev().take(5).cloned().collect(),
        })
    }
}
