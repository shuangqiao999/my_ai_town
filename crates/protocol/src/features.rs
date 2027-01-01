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
    /// 动作目录、状态和场景裁剪框架；关闭时旧动作注入与执行不变。
    pub actions_core: bool,
    /// 未登记意图提示与 set_goal 引导。
    pub growth_intent_goal: bool,
    /// 已学到但未执行的教训追踪。
    pub growth_pending_lessons: bool,
    /// 人物最后已知位置与过时判断。
    pub growth_last_seen: bool,
    /// 校准结果进入生活决策与反思。
    pub growth_calibration_feedback: bool,
    /// 动作权限元数据与反思前权限校验。
    pub growth_permission_guard: bool,
    /// 连续空动作、重复想法与想法到动作的强制转换。
    pub action_enforcement: bool,
    /// 生存紧急状态注入与 Pre 反思短路。
    pub survival_short_circuit: bool,
    /// 水分或饱腹紧急时直接执行前往补给点、饮水或进食。
    pub survival_autopilot_eat_drink: bool,
    /// 精力紧急时直接执行前往床铺睡觉，不经模型。
    pub survival_autopilot_sleep: bool,
    /// 空闲且没有新事件、需求平稳时，由代码代替模型推迟下一轮思考；有新事件立刻恢复。
    pub idle_event_gate: bool,
    /// 把疾病、受伤、中毒、寒冷和危险分级后放进观察。
    pub survival_threats_observation: bool,
    /// Pre 要求模型显式评估生存威胁，并在严重威胁下优先检查。
    pub survival_threats_pre_assessment: bool,
    /// 行动后由运行器判定并覆盖 survival_neglect。
    pub survival_neglect_priority: bool,
    /// 生存失败不污染主教训库；secondary 误用降权进整理。
    pub survival_growth_boundary: bool,
    /// 意图未登记目标的连续检测与 set_goal 简化。
    pub goal_registration_guard: bool,
    /// 台词出现但没有邀请工具时的拦截与重试。
    pub speech_invitation_guard: bool,
    /// 停滞复盘与二阶学习最小成功样本保护。
    pub growth_meta_guard: bool,
    /// 周期性成长复盘（教训审计、整理、校准）只在确有新东西可学时触发；没有就跳过。
    pub growth_worthwhile_gate: bool,
    /// 二阶段学习第一组总开关，包含 A/B/C。
    pub growth_stage1_enabled: bool,
    /// Candidate 的加速升级路径。
    pub growth_candidate_acceleration: bool,
    /// Pre 对低置信 Candidate 的谨慎使用。
    pub growth_low_confidence_lessons: bool,
    /// 二阶学习各模块，默认全部启用。
    pub growth_post_review_v2: bool,
    pub growth_pre_reflection_v3: bool,
    pub growth_meta_learning: bool,
    pub growth_consolidation_v2: bool,
    pub growth_lesson_lifecycle: bool,
    /// 生活主决策注入过滤后的结构化教训（适用条件、状态、置信度）。
    pub growth_lesson_injection: bool,
    /// 按玩法与地图处境注入策略要点、回合提醒并调整成长节奏。
    pub strategy_layer: bool,
    /// 居民去世后自动从村民库再请一位入住：死者住宅腾给新人，活人数不超过建镇以来的最高值；玩法进行中不补。
    pub population_refill: bool,
}
