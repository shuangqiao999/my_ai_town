# 决策记录：生存元目标

- 状态：已丢弃
- 日期：2026-12-01
- 影响范围：生存紧急档、critical 决策、observation 生存信号、Post 生存失败归因
- 当前替代：生存仍由普通目标、提示词和身体规则处理；没有系统级硬中断

## 决策

不重新实施“生存是元目标”修复。保留一阶与二阶学习的现有链路，不为生存单独增加系统级硬中断。

## 背景

曾计划把生存从“目标列表里的第一项”提升为“所有目标的前提”，包含：

1. observation 顶部生存状态硬信号。
2. emergency 时 Pre-Action Reflection 短路，不评估 lesson_applicability / lesson_usage_plan。
3. critical 时不调用模型，直接执行预设生存动作。
4. emergency 时 available_tools 只保留生存相关工具。
5. Post-Action Review 新增 survival_neglect，并阻止进入 Meta-Learning。
6. set_goal 拒绝把“活下去”“生存”登记成普通目标。
7. 主提示词和地图世界观强化生存元规则。

## 丢弃原因

1. 当前 27B 在默认求生地图和 2 角色局中可以存活 8 天以上，生存不是当前阻塞项。
2. 生存元目标的修复在硬回退到 `98afb6a1` 时被整体丢弃；此前的修复 4 提交 `71c55f4f` 不再位于主线。
3. 当前更重要的问题是二阶学习没有输入、set_goal 不触发、社交行为没有发生；优先处理这些训练和学习链路问题。
4. 系统级生存中断会改变所有模型的行为边界，过早引入会让当前跑局对比失去基线。

## 当前行为

- 生存仍通过普通目标、提示词优先级、身体规则和 survival_hints 处理。
- emergency / critical 没有系统级短路。
- critical 是否调用模型仍由现有 `wants_request` 和身体状态决定，不存在“系统直接执行生存动作”的固定流程。
- Post 没有 `survival_neglect` 归因。
- set_goal 目前不拒绝“生存”类目标。
- 这些行为对 27B 可以接受，对 9B 或更低能力模型可能仍然不够。

## 什么时候需要重做

满足任一条件时重新评估：

1. 需要支持 9B 或更低能力模型，并观察到因犹豫、评估教训、登记目标、社交而错过生存窗口。
2. 27B 在生存地图出现可归因于元任务拖延的死亡。
3. 更换模型后，低能力模型持续出现长时间无动作、critical 前未采取生存动作。
4. 用户明确要求恢复生存元目标行为。

## 重做时的开关设计

不要做全局开关，也不要按模型名字硬编码。按模型能力开关：

- 在居民模型绑定或模型能力配置中增加生存元目标能力，例如 `survival_meta_guard: true/false`。
- 27B 等能力足够的模型默认关闭。
- 9B 或更低能力模型默认开启。
- 同一世界允许不同居民使用不同设置。
- 关闭时，存档、协议、提示词、观察和请求与当前版本一致。
- 开启时，只对开启的居民应用生存硬中断，不影响其他居民。
- 所有开关不写入世界存档，只随应用/模型配置读取。

建议的开关边界：

- `survival_meta_observation`：observation 生存状态硬信号
- `survival_meta_pre_short_circuit`：Pre 反思生存短路
- `survival_meta_critical_interrupt`：critical 不调用模型，直接执行生存动作
- `survival_meta_post_attribution`：Post 的 survival_neglect 归因与 Meta-Learning 门控
- `survival_meta_prompt`：主提示词与地图世界观强化

这些开关可以合并为一个能力等级，但内部仍应能分别验证。

## 重做时的具体内容

### observation

顶部增加生存状态区块，至少包含：

- 水分、饱腹、健康
- 恶化速率
- 到无法行动状态的预计时间
- 最近水源、食物点及步行时间
- emergency / critical 对应行动指令

### Pre-Action Reflection

- emergency：不输出 lesson_applicability / lesson_usage_plan，只选择前往补给、饮水、进食、治疗或求助。
- critical：只选择求助或等待救助。
- warning：可正常评估，但限制二阶适用性条目数量，并明确优先补给。

### 主生活决策

- critical：不请求模型，直接执行“补水/进食/求助/等待”的预设动作序列。
- emergency：工具列表只保留生存相关动作，非生存社交、非生存 set_goal 和教训评估不出现。

### Post-Action Review

- 新增 `survival_neglect` 归因，并优先于 action_choice / lesson_misapplication。
- `survival_neglect` 不进入 Meta-Learning，直接强化生存优先提示。

### Goal 系统

- 不接受“活下去”“生存”“保命”这类元目标。
- 生存不进入目标列表；具体目标只能是“去哪里取水”“找什么食物”等可执行行动。

### 提示词

- 生存是前提，不是目标列表第一项。
- emergency / critical 时没有“再等等”“马上就好”“评估完这条就去”的空间。
- 安全状态下仍允许为目标、承诺和关系做有限冒险。

## 不重做时的限制

- 低能力模型仍可能把生存当成可协商目标。
- emergency / critical 时模型仍可能先评估教训或登记目标。
- observation 的 survival_hints 是补给提示，不是系统级硬信号。
- 如果 9B 再次出现“想而不做直至死亡”，不能把当前版本视为已支持低能力模型。

## 重做验收

如果未来重做，至少验证：

1. emergency 时 Pre 不输出 lesson_applicability / lesson_usage_plan。
2. critical 时不调用模型决策。
3. critical 直接执行生存动作或等待救助。
4. Post 的 survival_neglect 不进入 Meta-Learning。
5. set_goal 拒绝“生存”类元目标。
6. 关闭能力开关时，行为与当前版本一致。
7. 生存状态只进 observation 和角色卡，不进公共事件流。
8. 旧存档可读。
9. 27B 在关闭开关时行为不退化。
10. 9B 在开启开关时不再因元任务拖延而死亡。

## 相关记录

- 硬回退基线：`98afb6a1`
- 被丢弃的生存修复提交：`71c55f4f`
- 当前 P0/P1/P2 断点标签：
  - `stable-p0-consolidation`
  - `stable-p1-intent-goal`
  - `stable-p2-social-diagnostic`
  - `stable-p0-immediate-consolidation`
  - `stable-p0-tests`

## 补充决策：Candidate 的降级门槛

- 日期：2026-12-01
- 状态：已采纳
- 范围：任务 A 的 candidate 加速升级

### 决策

单次 harmful 立即把 Candidate 或 Supported 降为 Weakened。

### 理由

- 升级需要两次同向证据，降级不能比升级更宽松。
- 一条教训一旦实际害了角色，应立刻降低信任，避免继续套用。
- 任务 A 只加速“升级”，不提高“降级”门槛。

### 影响

- `record_lesson_effect_accelerated` 收到 harmful 时立即降级。
- 任务 C 的误用信号仍可在此基础上触发二阶学习。
- 若未来要改成“连续两次 harmful 才降级”，必须作为单独决策并说明收益。
