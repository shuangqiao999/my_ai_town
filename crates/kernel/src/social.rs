//! 关系：对某个人的好感、信任和畏惧。开关关闭时不读不写。
use crate::actor::Relationship;
use protocol::RelationshipView;

fn clamp(value: f64, low: f64, high: f64) -> f64 {
    value.clamp(low, high)
}

impl crate::World {
    pub fn adjust_relationship(
        &mut self,
        from: &str,
        to: &str,
        affinity: f64,
        trust: f64,
        fear: f64,
    ) {
        if !self.features.relationships || from == to {
            return;
        }
        if !self.actors.contains_key(from) || !self.actors.contains_key(to) {
            return;
        }
        let entry = self
            .actor_mut(from)
            .relationships
            .entry(to.to_string())
            .or_default();
        entry.affinity = clamp(entry.affinity + affinity, -100.0, 100.0);
        entry.trust = clamp(entry.trust + trust, -100.0, 100.0);
        entry.fear = clamp(entry.fear + fear, 0.0, 100.0);
        if entry == &Relationship::default() {
            self.actor_mut(from).relationships.remove(to);
        }
    }

    pub fn relationship_views(&self, actor: &str) -> Vec<RelationshipView> {
        if !self.features.relationships {
            return vec![];
        }
        let Some(a) = self.actors.get(actor) else {
            return vec![];
        };
        let mut views: Vec<_> = a
            .relationships
            .iter()
            .filter_map(|(id, rel)| {
                let other = self.actors.get(id)?;
                Some(RelationshipView {
                    actor_id: id.clone(),
                    name: other.name.clone(),
                    affinity: rel.affinity,
                    trust: rel.trust,
                    fear: rel.fear,
                })
            })
            .collect();
        views.sort_by(|a, b| b.affinity.total_cmp(&a.affinity));
        views
    }

    pub fn adjust_emotions(&mut self, actor: &str, valence: f64, stress: f64, grief: f64) {
        if !self.features.emotions {
            return;
        }
        let Some(a) = self.actors.get_mut(actor) else {
            return;
        };
        a.emotions.valence = clamp(a.emotions.valence + valence, -100.0, 100.0);
        a.emotions.stress = clamp(a.emotions.stress + stress, 0.0, 100.0);
        a.emotions.grief = clamp(a.emotions.grief + grief, 0.0, 100.0);
    }

    pub fn emotion_view(&self, actor: &str) -> Option<protocol::EmotionView> {
        if !self.features.emotions {
            return None;
        }
        let e = &self.actors.get(actor)?.emotions;
        Some(protocol::EmotionView {
            valence: e.valence,
            stress: e.stress,
            grief: e.grief,
        })
    }

    pub(crate) fn settle_emotions(&mut self) {
        if !self.features.emotions {
            return;
        }
        for a in self.actors.values_mut() {
            a.emotions.valence *= 0.9;
            a.emotions.stress *= 0.85;
            a.emotions.grief *= 0.95;
            if a.emotions.valence.abs() < 0.1 {
                a.emotions.valence = 0.0;
            }
            if a.emotions.stress < 0.1 {
                a.emotions.stress = 0.0;
            }
            if a.emotions.grief < 0.1 {
                a.emotions.grief = 0.0;
            }
        }
    }

    pub fn add_grievance(&mut self, actor: &str, target: &str, severity: f64, cause: &str) {
        if !self.features.conflicts || actor == target {
            return;
        }
        if !self.actors.contains_key(actor) || !self.actors.contains_key(target) {
            return;
        }
        let now = self.minutes;
        let entry = self
            .actor_mut(actor)
            .grievances
            .entry(target.into())
            .or_default();
        entry.severity = clamp(entry.severity + severity, 0.0, 100.0);
        entry.cause = cause.into();
        entry.last_at = now;
    }

    pub fn conflict_views(&self, actor: &str) -> Vec<protocol::ConflictView> {
        if !self.features.conflicts {
            return vec![];
        }
        let Some(a) = self.actors.get(actor) else {
            return vec![];
        };
        let mut views: Vec<_> = a
            .grievances
            .iter()
            .filter(|(_, g)| g.severity > 0.0)
            .filter_map(|(id, g)| {
                let other = self.actors.get(id)?;
                Some(protocol::ConflictView {
                    actor_id: id.clone(),
                    name: other.name.clone(),
                    severity: g.severity,
                    cause: g.cause.clone(),
                })
            })
            .collect();
        views.sort_by(|a, b| b.severity.total_cmp(&a.severity));
        views
    }

    pub(crate) fn settle_grievances(&mut self) {
        if !self.features.conflicts {
            return;
        }
        for a in self.actors.values_mut() {
            for g in a.grievances.values_mut() {
                g.severity *= 0.95;
            }
            a.grievances.retain(|_, g| g.severity >= 0.1);
        }
    }
}
