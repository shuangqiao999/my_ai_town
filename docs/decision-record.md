# 决策记录：生存元目标

- 状态：已重新实现，范围限定为「吃喝硬执行 + 其他生存威胁智能抉择但倾向排第一」
- 日期：2026-12-01
- 影响范围：observation 生存信号、吃喝 autopilot、Pre 生存威胁评估、Post 生存归因、二阶学习边界

## 决策

生存元目标重新实现，但不恢复全局硬中断。

- 吃喝（水分、饱腹）：代码硬执行。进入 emergency / critical 时直接前往补给点并饮水或进食，不调用模型做生活决策。完成后只调用 `AutopilotThought` 生成一句心声。
- 其他生存威胁（疾病、受伤、寒冷、危险、中毒）：模型根据当前情景判断。代码只保证三件事：observation 显示威胁分级、Pre 必须输出 `survival_threat_assessment`、Post 事后记录 `survival_neglect`。
- 不做强制修正。severe 威胁未处理时，模型仍可决定先做别的，但必须显式说明理由并承担风险。
- 不做 critical 全场景不调用模型。只有吃喝不调用；其他生存威胁仍交给模型。
- 生存紧急时二阶学习延后但不丢弃：Meta-Learning、Consolidation、Lifecycle、Calibration 暂停启动，保留待审核修正、待整理教训、生命周期计数和 Meta 队列；紧急解除后自动恢复。Post 仍记录本轮结果，避免丢失行动效果；不因生存紧急删除任何学习数据。
- 不做“连续 3 次 survival_neglect 暂停二阶学习”。只记录 trace，供人工审计。

## 理由

- 吃喝是执行问题，不是判断问题。让代码直接执行比让模型反复排序更稳定。
- 疾病、受伤、寒冷、危险、中毒需要情境判断。强制修正会剥夺模型判断“先做什么”的空间。
- 只看提示词，模型可能假装没看到威胁。`survival_threat_assessment` 让“是否处理、为什么”显式留下记录。
- 强制修正会让生存威胁变成另一个硬规则，掩盖模型判断错误。事后归因更容易复盘。
- 27B 已能在求生地图存活较长时间；本设计不改变它的判断，只让判断可审计。对 9B，能改善吃喝排序造成的死亡，但仍无法修复格式崩溃和其他决策错误。
- 生存紧急时继续启动二阶模型请求会与求生动作争抢模型额度和时间，也容易在信息不全时把临时求生行为误学成长期经验。延后而不是丢弃，兼顾生存优先和教训闭环。

## severe 严格性

- 只有明确数据才标 severe：已在失温状态、已在危险范围内、健康已因该威胁下降。
- 近似数据最高标 moderate，并标 `approximate: true`。
- 宁可漏报（moderate 让模型自己判断），不要误报（severe 误导模型放下一切）。
- 当前实现中：条件威胁在健康明显偏低时标 severe；雪/雨/雷暴室外且尚未失温时标 moderate approximate；火灾和雷暴露天标 severe。

## 与二阶学习的关系

- 吃喝 autopilot 期间没有生活决策，不触发 Pre、Post、Consolidation、Lifecycle、Meta-Learning。
- primary `survival_neglect` 不写 `pending_lessons`、不写 `pending_revisions`、不写 `pending_meta_lessons`，不触发 Meta-Learning。
- secondary `lesson_misapplication` 写为 `survival_context: true`，importance × 0.5，交给下一轮 Consolidation 统一处理，不立即触发 Meta-Learning。
- 生存紧急时 Consolidation / Lifecycle 不暂停。

## Feature flags

- `survival_autopilot_eat_drink`：吃喝硬执行。
- `survival_threats_observation`：生存威胁 observation 分级区块。
- `survival_threats_pre_assessment`：Pre 必填 `survival_threat_assessment`，severe 下优先检查。
- `survival_neglect_priority`：Post 运行器判定并覆盖 `survival_neglect`。
- `survival_growth_boundary`：primary 不进二阶，secondary 降权进整理。

所有开关关闭时回到本功能之前的观察、Pre、Post 和二阶行为。

旧存档里 `action_reflection` 为关闭的会话，在支持的模型上静默迁移为开启。迁移不弹窗、不改人设，也不因请求数和 token 消耗回退。

## 前提与限制

- 当前实现面向 27B 及云端模型。若以后支持 9B 或更低能力模型，可能需要扩展“critical 时所有生存威胁都不调用模型”等保护。
- `survival_neglect` 是运行器判定：健康下降 ≥ 5，或水分/饱腹下降 ≥ 10；同时本轮存在 moderate / severe 威胁，且没有直接处理该威胁的动作。
- 模型仍可能判断错误；本设计记录错误但不保证生存。
- 生存威胁只进 observation 和角色卡，不进公共事件流。

## 补充决策：Candidate 的降级门槛

- 日期：2026-12-01
- 状态：已采纳
- 范围：任务 A 的 candidate 加速升级

### 决策

单次 harmful 立即把 Candidate 从 Supported 降为 Weakened。

### 理由

- 升级需要两次同向证据，降级不能比升级更宽松。
- 一条教训一旦实际害了角色，应立刻降低信任，避免继续套用。
- 任务 A 只加速“升级”，不提高“降级”门槛。

### 影响

- `record_lesson_effect_accelerated` 收到 harmful 时立即降级。
- 任务 C 的误用信号仍可在此基础上触发二阶学习。
- 若未来要改成“连续两次 harmful 才降级”，必须作为单独决策并说明收益。
