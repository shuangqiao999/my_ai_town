//! 分阶段功能的全局开关。默认全关；关闭时新观察、新工具和新命令都不出现。
//! 开关由应用配置文件指向的 features.json 读入，不写入世界存档。
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FeatureFlags {
    pub resources: bool,
    pub ownership: bool,
    pub skills: bool,
    pub relationships: bool,
    pub emotions: bool,
    pub growth: bool,
    pub conflicts: bool,
    pub lifecycle: bool,
    pub culture: bool,
    pub economy: bool,
    pub finance: bool,
    pub optimize_stale: bool,
    pub optimize_context: bool,
    pub optimize_consolidation: bool,
    pub optimize_goals: bool,
    pub optimize_format: bool,
}
