//! 感知：谁能看见谁、谁只能听见动静、身处明处还是暗处。
//! 内核只给本人可感知的范围，不把整张地图或别人的私密状态交给观察。这里用现有处所、
//! 落脚点和空间坐标做近似：同一处所默认可见；黑暗、隔间和躲藏会收窄范围；声音只报有动静，不报身份。

use crate::{actor::Actor, state::StateKind, World};
use protocol::{At, Exposure, WeatherKind};

/// 光线的三档：明亮时同一处所都看得见，昏暗只看得清近处，黑暗只看得见身边。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightLevel {
    Bright,
    Dim,
    Dark,
}

impl LightLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bright => "bright",
            Self::Dim => "dim",
            Self::Dark => "dark",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Bright => "明亮",
            Self::Dim => "昏暗",
            Self::Dark => "黑暗",
        }
    }
}

/// 昏暗和黑暗下能看清的距离（米）。
const DIM_SIGHT_METRES: f64 = 24.0;
const DARK_SIGHT_METRES: f64 = 6.0;
/// 能听清大约这么远的声音；躲着的人只让近处的人听见动静。
const HEARING_METRES: f64 = 40.0;
const HIDDEN_HEARING_METRES: f64 = 12.0;

impl World {
    /// 这个人此刻眼里的亮度。室内夜里只是昏暗；露天夜里是黑暗；雷暴会再压暗一档。
    pub fn light_level(&self, actor: &str) -> LightLevel {
        let exposure = self.exposure_at(actor);
        if exposure == Exposure::Offstage {
            return LightLevel::Dark;
        }
        let daylight = crate::is_daylight(self.minutes);
        let mut light = match exposure {
            Exposure::Indoor => {
                if daylight {
                    LightLevel::Bright
                } else {
                    LightLevel::Dim
                }
            }
            Exposure::Outdoor => {
                if daylight {
                    LightLevel::Bright
                } else {
                    LightLevel::Dark
                }
            }
            Exposure::Unknown => {
                if daylight {
                    LightLevel::Dim
                } else {
                    LightLevel::Dark
                }
            }
            Exposure::Offstage => LightLevel::Dark,
        };
        if let Some(weather) = self.weather() {
            match weather.view.kind {
                WeatherKind::Thunderstorm => {
                    light = if exposure == Exposure::Outdoor {
                        LightLevel::Dark
                    } else {
                        LightLevel::Dim
                    }
                }
                WeatherKind::Rain | WeatherKind::LightRain | WeatherKind::Snow => {
                    if light == LightLevel::Bright {
                        light = LightLevel::Dim;
                    }
                }
                _ => {}
            }
        }
        light
    }

    /// 一个人此刻能看见的其他人。躲藏、离场、隔在另一个空间或被黑暗挡住的人不在里面。
    pub fn perceived_actors(&self, actor: &str) -> Vec<String> {
        let Some(me) = self.actor(actor) else {
            return vec![];
        };
        self.actor_ids()
            .into_iter()
            .filter(|id| id != actor && self.can_perceive_actor(actor, id))
            .filter(|_| me.present())
            .collect()
    }

    /// 一个人此刻能听见的其他人。看不见的人也可能被听见；声音不提供身份以外的细节。
    pub fn heard_actors(&self, actor: &str) -> Vec<String> {
        self.actor_ids()
            .into_iter()
            .filter(|id| id != actor && self.can_hear_actor(actor, id))
            .collect()
    }

    /// 观察者能不能看见目标。需要：都在场、同处所、目标没有躲藏；昏暗和黑暗还要够近；
    /// 已知空间不同（例如隔着室内外）时不算看见。
    pub fn can_perceive_actor(&self, observer: &str, target: &str) -> bool {
        let (Some(me), Some(other)) = (self.actor(observer), self.actor(target)) else {
            return false;
        };
        if observer == target || !me.present() || !other.present() || me.needs.body.dead {
            return false;
        }
        if me.locus.locale != other.locus.locale {
            return false;
        }
        if other
            .states
            .iter()
            .any(|state| state.kind == StateKind::Hidden)
        {
            return false;
        }
        if self.blocks_sight(me, other) {
            return false;
        }
        let Some(distance) = self.actor_distance(me, other) else {
            return true;
        };
        match self.light_level(observer) {
            LightLevel::Bright => true,
            LightLevel::Dim => distance <= DIM_SIGHT_METRES,
            LightLevel::Dark => distance <= DARK_SIGHT_METRES,
        }
    }

    /// 观察者能不能听见目标。躲着的人只有很近时才露出动静；隔着一整个处所听不见。
    pub fn can_hear_actor(&self, observer: &str, target: &str) -> bool {
        let (Some(me), Some(other)) = (self.actor(observer), self.actor(target)) else {
            return false;
        };
        if observer == target
            || !me.present()
            || !other.present()
            || me.needs.body.dead
            || other.needs.body.dead
        {
            return false;
        }
        if me.locus.locale != other.locus.locale {
            return false;
        }
        let hidden = other
            .states
            .iter()
            .any(|state| state.kind == StateKind::Hidden);
        let Some(distance) = self.actor_distance(me, other) else {
            return true;
        };
        distance
            <= if hidden {
                HIDDEN_HEARING_METRES
            } else {
                HEARING_METRES
            }
    }

    /// 两个人在已知空间里是否被墙分开。没有空间数据时按同一处所可见处理。
    fn blocks_sight(&self, a: &Actor, b: &Actor) -> bool {
        let Some((_, sa)) = self.actor_point(a) else {
            return false;
        };
        let Some((_, sb)) = self.actor_point(b) else {
            return false;
        };
        match (sa, sb) {
            (Some(x), Some(y)) => x != y,
            _ => false,
        }
    }

    /// 两个人在空间里的直线距离；没有坐标时返回 None（沿用同处所可见）。
    fn actor_distance(&self, a: &Actor, b: &Actor) -> Option<f64> {
        let (pa, _) = self.actor_point(a)?;
        let (pb, _) = self.actor_point(b)?;
        Some(((pa[0] - pb[0]).powi(2) + (pa[2] - pb[2]).powi(2)).sqrt())
    }

    /// 人物在已知空间里的坐标和所属空间。落脚点先查精确导航；没有时再查自由行走地图。
    fn actor_point(&self, a: &Actor) -> Option<([f64; 3], Option<String>)> {
        match &a.locus.at {
            At::Free {
                position,
                elevation,
                space,
                ..
            } => Some((
                [position[0], elevation.unwrap_or(0.0), position[1]],
                Some(space.clone()),
            )),
            At::Station { station } => {
                if let Some(nav) = self.topo.navigation.as_ref() {
                    if let Some(s) = nav.stations.iter().find(|s| &s.id == station) {
                        return Some((s.position, None));
                    }
                }
                self.walk_map
                    .as_ref()
                    .and_then(|map| map.stations.get(station))
                    .map(|s| ([s.position[0], 0.0, s.position[1]], Some(s.space.clone())))
            }
            At::Transit { .. } | At::Offstage => None,
        }
    }
}
