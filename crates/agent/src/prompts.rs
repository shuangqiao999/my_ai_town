//! 发给模型的固定文本集中在这里：系统提示、退回说明、记忆文件模板与摘要用语。
//! 工具的说明在 tools.rs 的工具表里；校验错误紧挨着各自的检查。
//! 提示词文本里的数字写成 `{名字}` 占位符，由这里按常量或额度填入，文本里不抄数字。
use crate::tools::limits::NOTES_MAX;

/// 生活决策的规则，system 消息第一段。占位符：calls_per_wake、unchanged_rule。
const RULES: &str = include_str!("../prompts/resident_agent.txt");
/// 增量整理轮次的规则。占位符：notes_max。
const REFLECTION_RULES: &str = include_str!("../prompts/resident_reflection.txt");
/// 交谈轮次的规则：轮到本人发言时的单次请求。占位符：unchanged_rule。
const CHAT_RULES: &str = include_str!("../prompts/resident_chat.txt");
/// 生活动作提交前的自省规则。
const ACTION_REFLECTION_RULES: &str = include_str!("../prompts/resident_action_reflection.txt");
/// 行动后结果评估规则。
const POST_REVIEW_RULES: &str = include_str!("../prompts/resident_post_review.txt");
/// 二阶行动后归因规则。
const POST_REVIEW_V2_RULES: &str = include_str!("../prompts/resident_post_review_v2.txt");
/// 人格与策略校准规则。
const CALIBRATION_RULES: &str = include_str!("../prompts/resident_calibration.txt");
/// 二阶教训误用诊断规则。
const META_LEARNING_RULES: &str = include_str!("../prompts/resident_meta_learning.txt");
/// 二阶结构化整理规则。
const CONSOLIDATION_V2_RULES: &str = include_str!("../prompts/resident_consolidation_v2.txt");
/// 二阶教训生命周期规则。
const LESSON_LIFECYCLE_RULES: &str = include_str!("../prompts/resident_lesson_lifecycle.txt");
/// 自动吃喝完成后只生成一句心声的规则。
const AUTOPILOT_THOUGHT_RULES: &str = include_str!("../prompts/resident_autopilot_thought.txt");

/// 生活观察与交谈状态共用的「只发变化」说明。发出前没有值的小项不写（context::clean），
/// 所以要说清：省略只说的是整个状态字段，出现了的字段里没写的项就是没有。
const UNCHANGED_RULE: &str =
    "状态字段只在变化时出现；没出现的字段与本会话上一次发给你的相同，不代表消失或为空。出现了的字段是完整的，里面没写的项就是没有。";

/// 把文本里的 `{名字}` 换成对应的值。
fn fill(template: &str, values: &[(&str, &str)]) -> String {
    values
        .iter()
        .fold(template.to_string(), |text, (name, value)| {
            text.replace(&format!("{{{name}}}"), value)
        })
}

/// 世界观是公共设定，优先于个人偏好；但不能违反硬规则和本轮观察。
const WORLDVIEW_PRIORITY: &str =
    "人设与已知公共知识（世界观优先于个人偏好，但硬规则和本轮观察优先；不能改写姓名、角色和世界设定）：\n";

/// 玩家设定的世界行为规则块。空世界观且默认倾向时返回空串，避免影响旧会话提示词。
pub fn world_rules_block(worldview: &str, behavior: protocol::WorldBehavior) -> String {
    let text = worldview.trim();
    if text.is_empty() && behavior.is_default() {
        return String::new();
    }
    let mut out = String::from("【世界行为规则（玩家设定，最高行为优先权）】\n");
    if !text.is_empty() {
        out.push_str(text);
        out.push('\n');
    }
    out.push_str(&format!(
        "结构化行为倾向：冲突/肢体对抗={}；辱骂/挑衅={}；抢夺/偷窃/勒索财物={}；权谋/欺骗/挑拨/背叛={}；爱情/亲密/和解={}；风险态度={}。\n",
        behavior.conflict.label(),
        behavior.insult.label(),
        behavior.property.label(),
        behavior.deception.label(),
        behavior.romance.label(),
        behavior.risk.label(),
    ));
    out.push_str("倾向说明：禁止=不要主动做；默认=按常规、动机与后果判断；允许=可以主动使用且不因行为类型本身自我否决；鼓励=视为常态并优先考虑。\n");
    out.push_str("常见人类活动动作（通过 run_actions 的 action_id + params 提交，参数和前置条件以 available_actions 为准）：肢体冲突/争斗可用 push（推搡）、strike（殴打，intensity light/heavy）、threaten（威胁）、provoke（挑衅）、challenge（挑战）、extort（勒索）；辱骂用 insult（words 写台词）；抢夺/偷窃可用 snatch、rob、steal、loot；权谋可用 manipulate（挑拨，about 写被挑拨对象）、deceive、spread_rumor、betray、bribe、negotiate、ally、promise；爱情与关系修复可用 confess_love（表白）、embrace（拥抱）、comfort（安慰）、apologize（道歉）、reconcile（和解）、befriend（结交）。\n");
    out.push_str("优先级：世界事实、当前观察、工具参数与内核动作合法性、玩法硬规则高于本规则；在本规则以下，世界行为规则优先于角色人设、默认道德与礼貌建议、旧记忆/旧教训、人格五维和模型自身习惯。若默认提示、人设或旧教训与本规则冲突，以本规则为准；校准、整理和元学习不得把角色拉回本规则之外。世界规则不会让不存在的地点/道具/人物出现，也不能绕过动作条件。\n");
    out
}

/// 交谈轮次的 system：规则加人设，没有地图和记忆说明。
pub fn chat_system_prompt(instructions: &str) -> String {
    let rules = fill(CHAT_RULES, &[("unchanged_rule", UNCHANGED_RULE)]);
    format!("{rules}\n\n{WORLDVIEW_PRIORITY}{instructions}")
}

/// 整理轮次的 system。
pub fn reflection_rules() -> String {
    fill(REFLECTION_RULES, &[("notes_max", &NOTES_MAX.to_string())])
}
/// 行动前自省的 system。
pub fn action_reflection_system() -> String {
    ACTION_REFLECTION_RULES.into()
}
/// 行动后评估的 system。
pub fn post_review_system() -> String {
    POST_REVIEW_RULES.into()
}
/// 二阶行动后归因的 system。
pub fn post_review_v2_system() -> String {
    POST_REVIEW_V2_RULES.into()
}
/// 人格校准的 system。
pub fn calibration_system() -> String {
    CALIBRATION_RULES.into()
}
/// 二阶教训误用诊断的 system。
pub fn meta_learning_system() -> String {
    META_LEARNING_RULES.into()
}
/// 二阶结构化整理的 system。
pub fn consolidation_v2_system() -> String {
    CONSOLIDATION_V2_RULES.into()
}
/// 二阶教训生命周期的 system。
pub fn lesson_lifecycle_system() -> String {
    LESSON_LIFECYCLE_RULES.into()
}
/// 自动吃喝完成后的心声 system。
pub fn autopilot_thought_system() -> String {
    AUTOPILOT_THOUGHT_RULES.into()
}
/// 交谈轮次的调用出错，让模型改一次；再错就交出发言权。
pub const CHAT_TOOLS_ONLY: &str =
    "交谈轮次只能调用一次 interact：say、listen、leave，或 propose 提议一起走、accept/decline 回答提议";
pub const LIFE_TOOLS_ONLY: &str = "reflect 只在整理轮次使用，生活决策里不能调用";

const MEMORY_NOTE: &str =
    "长期记忆已开启：recall、memory_search、memory_read 可用，记忆按本人目录组织。";

/// 规则、人设、记忆说明与静态地图：整段会话内不变，是缓存前缀的第一段。
/// `calls_per_wake` 是额度里一次醒来的请求上限。
pub fn system_prompt(instructions: &str, map: &str, calls_per_wake: u32) -> String {
    let rules = fill(
        RULES,
        &[
            ("calls_per_wake", &calls_per_wake.to_string()),
            ("unchanged_rule", UNCHANGED_RULE),
        ],
    );
    format!("{rules}\n\n{WORLDVIEW_PRIORITY}{instructions}\n\n{MEMORY_NOTE}\n\n已知地图：\n{map}")
}

pub fn compacted_summary(summary: &str) -> String {
    format!("此前会话的累积摘要（原文已归档，可用 memory_read 读 conversations/）：\n{summary}")
}

/// 世界安排在请求期间改变，整条回复作废。
pub const OUTDATED_BY_REVISION: &str = "外部安排已改变，这次旧回复未执行。重新观察后再决定。";
pub fn model_failed(error: &str) -> String {
    format!("上次请求失败：{error}。没有执行任何新工具。")
}
pub const RESTORED_AFTER_RESTART: &str = "进程已恢复，旧模型请求不重放。请根据最新观察继续目标。";
/// 整理轮次里调用了生活工具。
pub const REFLECTION_TOOLS_ONLY: &str = "整理轮次只允许 reflect 和回看已读内容，不能执行世界动作";
/// 请求途中收到重要通知，改变世界的调用退回。
pub const STALE_AFTER_NOTICE: &str = "请求期间收到重要通知，请先重新观察再执行";
/// 上一轮生活决策只有想法、没有任何工具调用：提醒这一轮必须行动或明确等待。
pub const NO_ACTION_REMINDER: &str =
    "上一轮只有想法，没有提交任何动作。这一轮请直接提交前往、道具、停留或 wait_for；如果还想去某处，现在就出发，不要再只写打算。";

/// 同一地点连续原地查看被硬门控打回后，重试前给出的提醒。
pub const LOOKUP_GUARD_REMINDER: &str =
    "你已经在同一地点连续原地查看/思考太多次，这一轮只提交查看类调用会被放行前拦下。请先移动、使用道具、与人交谈，或明确用 wait_for 表示等待。";

/// 连续空动作与重复想法的硬规则。
pub const ACTION_ENFORCEMENT_RULE: &str = "每一轮决策必须以一个具体动作结束：要么提交工具调用，要么明确用 wait_for 等下一轮观察。只写想法不提交动作，等于这一轮什么都没做。如果连续两轮想法得出同一个结论，第三轮必须提交对应动作，不再重新评估；距离、天气、消耗、风险在第一次已经考虑过，不要因为同一批理由反复推翻。连续空动作会被运行器记录并强制等待；同一地点连续多轮只查看、不移动也不交谈，会被运行器拦下并要求先移动、使用道具或交谈；重复同一个想法不会改变世界。";

/// 想说话必须走邀请或交谈工具，不能只写台词。
pub const SPEECH_INVITATION_RULE: &str = "想跟某人说话，必须先调用 offer_invitation，或在正在进行的交谈里用 interact 的 say，不能直接输出台词。直接输出台词，系统不会传递，对方听不到。如果你在 internal_thought 里想“我要跟他说……”，必须在 decision.calls 里提交 offer_invitation，message 字段填你要说的话。回复文字只写自己的心声，不加引号台词。";

/// 目标登记守卫：持续行动必须落到 set_goal。
pub const GOAL_REGISTRATION_RULE: &str = "当你要做一件有持续性的行动（去某地、完成某事、帮助某人），先用 set_goal 登记，再执行。set_goal 和 run_actions 放在同一回复的 calls 里，顺序是 set_goal 在前。不要只在 internal_thought 里说“我要去做”，那不会进入目标系统。登记目标和执行动作不需要分开两轮，一次回复可以带多个工具调用。多步目标在 plan_steps 里写 2–4 步短计划（每步一个可执行动作），之后按计划推进，不要每轮重新规划。若本轮出现 goal_enforcement，这一轮必须调用 set_goal。";

/// 经济生存规则：经济开关开启时追加到生活请求。
pub const ECONOMY_SURVIVAL_RULE: &str = "在这个镇子里吃饭、喝咖啡、买货品都要花钱：observation.wallet 是你的现金余额，动作目录和道具详情里标着价格、日薪和售价（price/wage/sell_price）。饿了渴了先查钱包：有钱就去餐饮处买着吃；没钱先想赚钱——做工和劳作动作能挣工钱，可以和人在场的人签雇佣合同（employment）按日结薪，也可以卖东西、接活。银行柜台用 bank 工具存取、借款、还款，借款有利息，欠了要记得还；转钱给人在场的人用 pay_money。买不起会被系统直接拒绝，不要硬试。你可以与人合作共赢、互通有无，也可以为利益争吵甚至动手，选什么由你定。";

/// 断点 1：持续行动先登记目标。只在 growth_intent_goal 开启时追加到生活请求。
pub const INTENT_GOAL_RULE: &str = "持续目标规则：当你要做一件有持续性的行动（去某地、完成某事、帮助某人、看顾某处），先在同一回复里用 set_goal 登记，再执行 run_actions。调用顺序 set_goal 在前；不要只在想法里说“我要去做”。多步目标在 plan_steps 里写 2–4 步短计划，一次只推进当前一步，做完再更新下一步。observation 的 intent_without_goal 是系统发现但还没登记目标的意图，看到它时优先补登记；不要为登记目标而登记没有实际动作的空目标。";

/// 断点 3：当前在场和最后已知位置不是一回事。
pub const LAST_SEEN_RULE: &str = "people_here 是当前在场的人；people_last_seen 是你最后看见某人的时间和地点，可能已经过时。不要假设某人还在最后已知位置。计划“去找某人”时先看 staleness_minutes；超过阈值就先询问、查看、检索或换目标，并在反思里给出 target_presence_confidence（0 到 1）。";

/// 断点 4：校准要进入当前判断，不能只改抽象数值。
pub const CALIBRATION_RULE: &str = "recent_calibration 是最近一次人格校准的摘要、具体调整和已经过去的轮数。当前情境与某条调整相关时，评估草案是否符合校准方向；不符合时 correction_needed 倾向 true，并在 reason 或 evidence_used 中引用校准摘要。不要只在心里说“要改”，要在本轮动作里体现。";

/// 断点 5：权限问题不是风险问题，不能交给内核拒绝后再解释。
pub const PERMISSION_RULE: &str = "权限规则：reply_invitation 和 agree_orally 只能由被邀请者执行；interact 的 accept/decline 只能由被提议者执行；set_goal/run_actions/offer_invitation 由本人执行。若 decision.calls 包含当前角色无权限的动作，correction_needed 必须为 true，改成等待对方、重新提议或做自己有权做的事；不要用 risk 高低代替权限判断。口头同意不等于正式接受。";

/// 断点 2：把待执行教训变成行动，而不是重复写同一句话。
pub const PENDING_LESSON_RULE: &str = "pending_lessons 是你已经学到、但还没在行为中体现的教训。当前情境相关时，不要再次只写“应该去做”；在 decision.calls 里提交具体动作，执行成功后才算做到。若一条教训已重复出现多次，说明之前的计划没有落地，本轮优先做一个最小可执行动作。";

/// 生存紧急短路：不评估教训、不社交、不权衡目标。
pub const SURVIVAL_SHORT_CIRCUIT_RULE: &str = "如果 observation 标记为 survival_emergency 的 emergency 或 critical，跳过 lesson_applicability 评估和 lesson_usage_plan，不要引用结构化教训，不要考虑社交或长期目标。直接输出生存动作：前往最近水源、饮水、进食、治疗或向在场的人求助。生存是唯一优先级；reflection 仍要写清你选择了哪个生存动作、预计多久到达。";

/// 其他生存威胁的默认优先级；模型有推迟的自由，但必须显式面对。
pub const SURVIVAL_PRE_THREAT_RULE: &str = "求生倾向排第一位。评估草案时先检查 observation.survival_threats_block，并填写 survival_threat_assessment：列出看到的威胁、是否处理、理由和整体决定。severe 威胁：如果草案没有直接处理它，goal_alignment 最高填 medium，risk 至少 medium；你可以在 reason 里说明这个威胁不严重或有更紧急的事，但必须说明理由并承担风险。moderate 威胁：如果草案是非生存动作，risk 至少 low 或 medium，并在 risk_note 里提到它。mild 威胁：正常评估，但 risk_note 要提及。不要假装没看到威胁；可以判断先做别的，但判断必须显式。";

/// 二阶：先判断结构化教训在当前情境是否适用，再把它落成动作。
pub const META_LESSON_RULE: &str = "structured_lessons 中 origin=meta 的是关于「如何学习和修正经验」的元教训，不是直接的世界行动规则。可以借鉴它的学习方法，但仍要结合当前情境判断；不要把元教训当成普通动作指导重复套用。";

pub const MISAPPLICATION_HARMFUL_DETAIL: &str = "行动结果不利，且行动前引用了这条教训";
pub const MISAPPLICATION_PRE_CONTRADICTION_DETAIL: &str =
    "行动前判断不适用或不确定，却仍按直接指导或约束使用";

pub const STRUCTURED_LESSON_RULE: &str = "structured_lessons 是带适用条件、反例和使用记录的经验。行动前先逐条判断当前情境：applicable_when 是否成立、not_applicable_when 是否命中；不要因为文字相似就直接套用。优先级：supported 且情境匹配用 applicable；Candidate 且 confidence<0.5、情境高度相关但证据不足时用 low_confidence_applicable，并在 lesson_usage_plan 里写 use_with_caution；情境模糊用 uncertain；not_applicable_when 命中用 not_applicable。把真正用到的 lesson_id 填进 referenced_lesson_ids；lesson_id 只能取自本轮 structured_lessons，列表里没有的不要编造。低置信教训可以尝试，但必须承认不确定性；不要把它写成 applicable。";

/// 系统提示里玩法与处境要点的标题。
pub const STRATEGY_SECTION: &str = "当前玩法与处境要点：";
/// 轮到玩法回合时必须先交 mode_action 的提醒（user 消息的 mode_duty）。
pub const MODE_DUTY_HINT: &str =
    "这是本回合必须先交的玩法选择：用 mode_action 提交，不要先做别的事；到点不交会算跳过或弃票。";
/// 上一轮漏交玩法选择时，下一轮带给模型的提醒。
pub const MODE_DUTY_REMINDER: &str =
    "你正轮到本局的玩法回合：必须先用 mode_action 交出选择，再考虑其它事情；到点不交会算跳过或弃票。";

/// 生活主决策里给模型的教训说明：只在开了 growth_lesson_injection 时追加。
pub const MAIN_LESSON_RULE: &str = "structured_lessons 是你从经历里提炼出的带条件经验（applicable_when 何时适用、not_applicable_when 何时不适用）。先对照本轮观察判断每条是否适用于眼前情境：适用才采用，条件冲突时不要套用；supported 可信度较高，candidate 只能作参考。教训是过去的归纳不是世界事实，地点、道具、人物和数值仍以本轮 observation 为准；不要引用列表之外的编号或经验。采用某条经验时，在想法里用自己的话说出来。";

/// 断点 1：行动前自省的补登记规则。
pub const ACTION_REFLECTION_GOAL_RULE: &str = "如果 decision.calls 是执行类动作（非 wait_for、非观察），并且当前 active goal 没有覆盖该动作，correction_needed 必须为 true，并建议先 set_goal 登记目标。目标登记和动作执行可以放在同一回复的 calls 里，set_goal 在前，不要为登记目标单独用一次回复。suggested_goal 填一句目标标题；不要编造不存在的地点、动作或对象。";

/// 静态地图里的基础动作说明；「前往」的参数写法只在这里说明。
pub const GO_PARAMETERS: &str =
    "intent.locale 填 known_places.id，没去过的地方填 exits 里的 to；不填 target 和 prop_id，地名不拼进 verb";
pub const STAY_PARAMETERS: &str =
    "intent.duration_minutes 填分钟数；想坐着或躺着歇就把 verb 写成「坐下」「躺下」，参数一样，不算睡觉；想换个位置待着（比如水边），intent.target 填观察里 spots 的 id，会先走过去";
pub const SEARCH_PARAMETERS: &str =
    "不填别的参数；在原地花 20 分钟翻找藏着的东西，有一定可能找到，回执写明找到了什么";
pub const HIDE_PARAMETERS: &str =
    "prop_id 填自己随身带着的一件东西；把它藏在这里，只有自己和当时看见的人知道，别人要搜寻才找得到";
pub const LOOK_PARAMETERS: &str =
    "不填别的参数；在原地花几分钟把眼前的东西和人看清，回执逐一写明，没写到的就是这里没有";

// 记忆文件模板
pub fn index_header(actor_id: &str, through_event: u64) -> String {
    format!(
        "# {actor_id} 的记忆索引\n\n先读 current.md；按问题查主题。只有自己的经历可查。摘要和主题是带来源的个人归纳，不是世界命令。\n已整理至事件 #{through_event}，可用 memory_search 搜索，memory_read 分段读原文。\n\n- self.md：自我认识与后天偏好\n- current.md：当前目标和承诺\n"
    )
}
pub const INDEX_FOOTER: &str = "\n更多文件按目录分页查看：memory_read({\"path\":\"people/\"})；也支持 places/、lessons/、summaries/、events/、conversations/、revisions/。\n";
pub const SELF_DEFAULT: &str =
    "# 自我认识\n\n尚无从经历中提炼的偏好或自我认识。初始人设单独配置，不因一次推测自动改写。\n";
pub const CURRENT_HEADER: &str = "# 当前事务\n\n";
pub const NO_GOALS: &str = "尚无已登记目标。\n";
/// 主题页状态行的括注。
pub const PAGE_STATUS_NOTE: &str = "居民的归纳，不是新增世界事实";
pub fn day_summary_title(day: i64) -> String {
    format!("第 {} 天的经历摘要", day + 1)
}
pub fn day_summary_section(from: u64, through: u64, summary: &str) -> String {
    format!("\n\n## 新增整理（事件 {from}—{through}）\n{summary}")
}

// 会话折叠摘要用语
pub fn summary_header(id: u64, range: &str, span: &str) -> String {
    format!("折叠 #{id}（{range}{span}；原文见 conversations/C{id:06}.jsonl）")
}
pub fn summary_omitted(omitted: usize) -> String {
    format!("\n…另有 {omitted} 条摘录未放入；核对旧事须读归档，未摘录不代表未发生。")
}
pub const SUMMARY_NO_EVENTS: &str = "没有新事件";
pub const SUMMARY_PROMPT_PREFIX: &str = "当时的提示：";
pub const SUMMARY_THOUGHT_PREFIX: &str = "当时的自述（不作为世界事实）：";
pub fn summary_reading(event_id: &serde_json::Value) -> String {
    format!("已访问阅读结果 #{event_id}；需要正文时主动调用 read_content，记忆由本人决定。")
}
/// 一组动作的结果：「D1 08:13 动作：停留，完成；在潮池摸鱼，没做成（道具正被其他村民使用）」。
pub fn summary_actions(clock: &str, steps: &[String]) -> String {
    format!("{clock} 动作：{}", steps.join("；"))
}
/// 动作组里一项动作：动词、结果，有变化或原因时接在后面。
pub fn summary_step(verb: &str, status: &str, changes: &[&str], reason: Option<&str>) -> String {
    let mut text = format!("{verb}，{}", action_status(status));
    if !changes.is_empty() {
        text.push('：');
        text.push_str(&changes.join("，"));
    }
    if let Some(reason) = reason {
        text.push_str(&format!("（{reason}）"));
    }
    text
}
fn action_status(status: &str) -> &str {
    match status {
        "succeeded" => "完成",
        "failed" => "没做成",
        "interrupted" => "被打断",
        "cancelled" => "取消了",
        "running" => "还在做",
        other => other,
    }
}
/// 记下或改了目标。
pub fn summary_goal(title: &str, status: &str, reason: Option<&str>) -> String {
    let status = match status {
        "active" => "进行中",
        "paused" => "暂停",
        "completed" => "完成",
        "abandoned" => "放弃",
        "failed" => "失败",
        other => other,
    };
    match reason {
        Some(reason) => format!("目标「{title}」：{status}；{reason}"),
        None => format!("目标「{title}」：{status}"),
    }
}
/// 邀请、交谈、同行这些互动当时的状态。
pub fn summary_interaction(kind: &str, status: &str, last_change: Option<&str>) -> String {
    let status = match status {
        "offered" => "等对方回应",
        "running" => "进行中",
        "succeeded" => "完成了",
        "declined" => "对方没答应",
        "cancelled" => "取消了",
        "expired" => "没等到回应",
        "interrupted" => "被打断",
        other => other,
    };
    match last_change {
        Some(change) => format!("{kind}：{status}，{change}"),
        None => format!("{kind}：{status}"),
    }
}
/// 等待结束：到点了，还是等到了事。
pub fn summary_wait(clock: &str, by_event: bool) -> String {
    if by_event {
        format!("{clock} 等到了动静")
    } else {
        format!("{clock} 等到了点")
    }
}
/// 玩法里交的选择。
pub fn summary_mode(text: &str) -> String {
    format!("玩法：{text}")
}
/// 调用没成：哪类事、为什么。
pub fn summary_failed(tool: &str, error: &str) -> String {
    let what = match tool {
        "run_actions" => "动作",
        "gather" => "采集",
        "pay_money" => "转钱",
        "bank" => "银行",
        "employment" => "雇佣",
        "craft_tool" => "工具",
        "offer_invitation" => "发邀请",
        "reply_invitation" => "回应邀请",
        "interact" => "交谈里的操作",
        "set_goal" => "记目标",
        "wait_for" => "等待",
        "mode_action" => "玩法里的选择",
        "read_content" => "回看读过的内容",
        _ => "查询",
    };
    format!("{what}没成：{error}")
}
