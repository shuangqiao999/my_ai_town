//! 关系：对某个人的好感、信任和畏惧。开关关闭时不读不写。
use crate::actor::{EmotionDelta, RelationshipDelta};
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
        let now = self.minutes;
        let entry = self
            .actor_mut(from)
            .relationships
            .entry(to.to_string())
            .or_default();
        entry.affinity = clamp(entry.affinity + affinity, -100.0, 100.0);
        entry.trust = clamp(entry.trust + trust, -100.0, 100.0);
        entry.fear = clamp(entry.fear + fear, 0.0, 100.0);
        entry.last_delta = Some(RelationshipDelta {
            at: now,
            affinity,
            trust,
            fear,
        });
        if entry.affinity == 0.0
            && entry.trust == 0.0
            && entry.fear == 0.0
            && entry.last_delta.is_none()
        {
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
                    delta: rel.last_delta.map(|d| protocol::RelationshipDeltaView {
                        at: d.at,
                        affinity: d.affinity,
                        trust: d.trust,
                        fear: d.fear,
                    }),
                })
            })
            .collect();
        views.sort_by(|a, b| b.affinity.total_cmp(&a.affinity));
        views
    }

    pub fn adjust_emotions(&mut self, actor: &str, valence: f64, stress: f64, grief: f64) {
        self.adjust_emotions_with_reason(actor, valence, stress, grief, "日常变化");
    }

    pub fn adjust_emotions_with_reason(
        &mut self,
        actor: &str,
        valence: f64,
        stress: f64,
        grief: f64,
        reason: &str,
    ) {
        if !self.features.emotions {
            return;
        }
        let Some(a) = self.actors.get_mut(actor) else {
            return;
        };
        a.emotions.valence = clamp(a.emotions.valence + valence, -100.0, 100.0);
        a.emotions.stress = clamp(a.emotions.stress + stress, 0.0, 100.0);
        a.emotions.grief = clamp(a.emotions.grief + grief, 0.0, 100.0);
        a.emotions.last_reason = Some(reason.into());
        a.emotions.last_at = Some(self.minutes);
        a.emotions.last_delta = Some(EmotionDelta {
            valence,
            stress,
            grief,
        });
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
            reason: e.last_reason.clone(),
            at: e.last_at,
            delta: e.last_delta.map(|d| protocol::EmotionDeltaView {
                valence: d.valence,
                stress: d.stress,
                grief: d.grief,
            }),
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

    /// 死亡后的产权继承：关系最好且还活着的村民接手，没人接手就归无主。
    pub fn inherit_ownership(&mut self, dead: &str) {
        if !self.features.lifecycle || !self.features.ownership {
            return;
        }
        let props: Vec<String> = self
            .props
            .owners
            .iter()
            .filter(|(_, owner)| owner.as_str() == dead)
            .map(|(prop, _)| prop.clone())
            .collect();
        if props.is_empty() {
            return;
        }
        let heir = self
            .actors
            .get(dead)
            .filter(|_| self.features.relationships)
            .and_then(|a| {
                a.relationships
                    .iter()
                    .filter(|(id, _)| {
                        self.actors
                            .get(*id)
                            .is_some_and(|a| !a.needs.body.dead && id.as_str() != dead)
                    })
                    .max_by(|a, b| a.1.affinity.total_cmp(&b.1.affinity))
                    .map(|(id, _)| id.clone())
            })
            .or_else(|| {
                self.actors
                    .iter()
                    .find(|(id, a)| id.as_str() != dead && !a.needs.body.dead)
                    .map(|(id, _)| id.clone())
            });
        if let Some(heir) = heir {
            for prop in props {
                self.props
                    .set_owner(&prop, &heir, protocol::OwnedPropSource::Inheritance);
            }
            self.adjust_emotions_with_reason(&heir, -5.0, 8.0, 10.0, "亲人去世");
            let names = vec![
                self.actors
                    .get(dead)
                    .map_or(dead, |a| a.name.as_str())
                    .into(),
                self.actors
                    .get(&heir)
                    .map_or(heir.as_str(), |a| a.name.as_str())
                    .into(),
            ];
            self.record_culture_with_actors(
                "inheritance",
                1.0,
                Some("一位居民去世，产业被继承".into()),
                names,
            );
        } else {
            for prop in props {
                self.props.clear_owner(&prop);
            }
        }
    }
}
