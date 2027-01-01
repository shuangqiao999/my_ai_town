//! 新动作目录的执行适配：把稳定 action_id 转成世界状态变化。
//! 旧内建动作仍走 intent/force/prop 的原有路径。

use crate::{
    action_pool::ActionDef,
    error::{KernelError, Result},
    intent::Intent,
    state::{CharacterState, StateKind},
    World,
};
use protocol::{ActionDraft, EventInfo};

/// 这些 action_id 走语义动作路径；后续批次只在这里追加。
pub(crate) fn is_semantic(id: &str) -> bool {
    matches!(
        id,
        "snatch"
            | "strike"
            | "sprint"
            | "deceive"
            | "hide"
            | "insult"
            | "provoke"
            | "challenge"
            | "extort"
            | "manipulate"
            | "befriend"
            | "apologize"
            | "comfort"
            | "reconcile"
            | "confess_love"
            | "embrace"
            | "threaten"
            | "eavesdrop"
            | "peek"
            | "scout"
            | "tail"
            | "probe"
            | "spread_rumor"
            | "call_for_help"
            | "rescue"
            | "cover"
            | "watch"
            | "share"
            | "set_trap"
            | "sabotage"
            | "stash"
            | "mark"
            | "ignite"
            | "barricade"
            | "bandage"
            | "take_medicine"
            | "play_dead"
            | "feint"
            | "hold_breath"
            | "negotiate"
            | "bribe"
            | "promise"
            | "ally"
            | "betray"
            | "accept_social"
            | "reject_social"
    )
}

fn target(draft: &ActionDraft) -> Option<&str> {
    draft
        .recipient
        .as_deref()
        .or_else(|| draft.params.get("target").map(String::as_str))
}

fn param<'a>(draft: &'a ActionDraft, key: &str) -> Option<&'a str> {
    draft.params.get(key).map(String::as_str)
}

fn ensure_params(draft: &ActionDraft, def: &ActionDef) -> Result<()> {
    for key in draft.params.keys() {
        if !def.params.contains(&key.as_str()) {
            return Err(KernelError::action(format!(
                "动作 {} 不接受参数 {key}",
                def.action_id
            )));
        }
    }
    if draft.inventory.is_some() || draft.gather.is_some() || draft.writing.is_some() {
        return Err(KernelError::action(
            "新动作只使用 action_id/params 和对象字段",
        ));
    }
    Ok(())
}

fn actor_ref<'a>(w: &'a World, id: &str) -> Result<&'a crate::actor::Actor> {
    w.actor(id)
        .ok_or_else(|| KernelError::NoSuchActor(id.into()))
}

fn target_here(w: &World, actor: &str, target: &str) -> Result<()> {
    let me = actor_ref(w, actor)?;
    let other = actor_ref(w, target)?;
    if target == actor || other.is_avatar() || !other.present() {
        return Err(KernelError::action("目标不在眼前"));
    }
    if me.locus.locale != other.locus.locale {
        return Err(KernelError::action("目标不在同一地点"));
    }
    Ok(())
}

fn no_block(w: &World, actor: &str) -> Result<()> {
    if w.states(actor)
        .iter()
        .any(|state| state.kind.blocks_action())
    {
        return Err(KernelError::action("当前状态无法行动"));
    }
    Ok(())
}

pub(crate) fn check(w: &World, actor_id: &str, draft: &ActionDraft) -> Result<Intent> {
    let id = draft
        .action_id
        .as_deref()
        .ok_or_else(|| KernelError::action("新动作缺少 action_id"))?;
    let def = ActionDef::by_id(id).ok_or_else(|| KernelError::action(format!("未知动作 {id}")))?;
    ensure_params(draft, def)?;
    crate::action_check::check_worldview(w, actor_id, id)?;
    no_block(w, actor_id)?;
    match id {
        "snatch" => {
            let target = target(draft).ok_or(KernelError::action("抢夺缺少 target"))?;
            let item = draft
                .prop_id
                .as_deref()
                .or_else(|| param(draft, "item"))
                .ok_or(KernelError::action("抢夺缺少 item"))?;
            target_here(w, actor_id, target)?;
            if !w.can_notice(actor_ref(w, target)?) {
                return Err(KernelError::action("对方未醒着，抢夺会变成偷"));
            }
            if !w.inventory.carried_by(item, target) {
                return Err(KernelError::action("对方身上没有这件物品"));
            }
            w.inventory
                .check_seize(&w.topo, &w.props, target, actor_id, item)?;
        }
        "strike" => {
            let target = target(draft).ok_or(KernelError::action("殴打缺少 target"))?;
            target_here(w, actor_id, target)?;
            if !matches!(
                param(draft, "intensity").unwrap_or("light"),
                "light" | "heavy"
            ) {
                return Err(KernelError::action("intensity 只能是 light 或 heavy"));
            }
        }
        "sprint" => {
            let destination = draft
                .intent
                .locale
                .as_deref()
                .or_else(|| param(draft, "destination"))
                .ok_or(KernelError::action("快跑缺少 destination"))?;
            if !w.topo.is_dwell(destination) || !w.knows_way(actor_id, destination) {
                return Err(KernelError::action("快跑目的地未知"));
            }
            if !actor_ref(w, actor_id)?.needs.can_move() {
                return Err(KernelError::action("体力不足，无法快跑"));
            }
        }
        "deceive" => {
            let target = target(draft).ok_or(KernelError::action("迷惑缺少 target"))?;
            target_here(w, actor_id, target)?;
            if param(draft, "claim").is_none_or(|v| v.trim().is_empty()) {
                return Err(KernelError::action("迷惑缺少 claim"));
            }
            if w.states(target)
                .iter()
                .any(|s| s.kind == StateKind::Wary && s.target.as_deref() == Some(actor_id))
            {
                return Err(KernelError::action("对方已经警惕你，迷惑无效"));
            }
        }
        "hide" => {
            if param(draft, "spot").is_none_or(|v| v.trim().is_empty()) {
                return Err(KernelError::action("躲藏缺少 spot"));
            }
        }
        "threaten" => {
            let target = target(draft).ok_or(KernelError::action("威胁缺少 target"))?;
            target_here(w, actor_id, target)?;
            if param(draft, "demand").is_none_or(|v| v.trim().is_empty()) {
                return Err(KernelError::action("威胁缺少 demand"));
            }
        }
        "accept_social" | "reject_social" => {
            let id = param(draft, "offer_id")
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(|| KernelError::action("回应约定缺少 offer_id"))?;
            let offer = w
                .social_offer(id)
                .ok_or_else(|| KernelError::action("没有这项约定，可能已过期"))?;
            if offer.to != actor_id {
                return Err(KernelError::action("这项约定不是发给你的"));
            }
            if offer.expires_at <= w.minutes() {
                return Err(KernelError::action("这项约定已经过期"));
            }
        }
        "betray" => {
            let target = target(draft).ok_or(KernelError::action("背叛缺少 target"))?;
            target_here(w, actor_id, target)?;
            if w.alliance_with(actor_id, target).is_none() {
                return Err(KernelError::action("你们没有结盟，无法背叛"));
            }
        }
        "insult" | "provoke" | "challenge" => {
            let target = target(draft).ok_or(KernelError::action("对方缺少 target"))?;
            target_here(w, actor_id, target)?;
            if param(draft, "words").is_none_or(|v| v.trim().is_empty()) {
                return Err(KernelError::action("需要写明挑衅或辱骂的话（words）"));
            }
        }
        "extort" => {
            let target = target(draft).ok_or(KernelError::action("勒索缺少 target"))?;
            target_here(w, actor_id, target)?;
            if param(draft, "demand").is_none_or(|v| v.trim().is_empty()) {
                return Err(KernelError::action("勒索缺少要求（demand）"));
            }
        }
        "manipulate" => {
            let target = target(draft).ok_or(KernelError::action("挑拨缺少 target"))?;
            target_here(w, actor_id, target)?;
            if param(draft, "about").is_none_or(|v| v.trim().is_empty()) {
                return Err(KernelError::action("挑拨缺少对象（about）"));
            }
        }
        "befriend" | "apologize" | "comfort" | "reconcile" | "confess_love" | "embrace" => {
            let target = target(draft).ok_or(KernelError::action("缺少 target"))?;
            target_here(w, actor_id, target)?;
        }
        "set_trap" | "sabotage" | "barricade" | "ignite" | "mark" => {
            // 这些动作的 target 是物、地点或口令，不是眼前的人。
        }
        _ => {
            if let Some(target) = target(draft) {
                target_here(w, actor_id, target)?;
            }
        }
    }
    Ok(Intent::Semantic {
        action_id: id.into(),
        params: draft.params.clone(),
        minutes: def.cost.minutes.max(1.0),
    })
}

pub(crate) fn finish(w: &mut World, actor_id: &str, draft: &ActionDraft) -> Result<Vec<String>> {
    let id = draft
        .action_id
        .as_deref()
        .ok_or_else(|| KernelError::action("新动作缺少 action_id"))?;
    let _def = ActionDef::by_id(id).ok_or_else(|| KernelError::action(format!("未知动作 {id}")))?;
    let me = actor_ref(w, actor_id)?.name.clone();
    let minutes = w.minutes;
    match id {
        "snatch" => {
            let target = target(draft)
                .ok_or(KernelError::action("抢夺缺少 target"))?
                .to_owned();
            let item = draft
                .prop_id
                .clone()
                .or_else(|| param(draft, "item").map(str::to_owned))
                .ok_or(KernelError::action("抢夺缺少 item"))?;
            let target_name = actor_ref(w, &target)?.name.clone();
            let item_name = w
                .topo
                .prop(&item)
                .map(|p| p.name.clone())
                .unwrap_or_else(|| item.clone());
            let bonus = w
                .states(&target)
                .iter()
                .map(|s| s.success_bonus("snatch"))
                .sum::<f64>();
            let percent = ((0.60 + bonus) * 100.0).clamp(0.0, 100.0) as u32;
            if w.happenings.roll(percent) {
                w.inventory
                    .seize(&mut w.topo, &mut w.props, actor_id, &item);
                w.refresh_inventory();
                w.apply_state(
                    &target,
                    CharacterState::new(
                        StateKind::Wary,
                        format!("{me}抢夺"),
                        minutes,
                        Some(60.0),
                        Some(actor_id.into()),
                    ),
                )?;
                w.apply_state(
                    actor_id,
                    CharacterState::new(
                        StateKind::Exposed,
                        "抢夺被目击",
                        minutes,
                        Some(15.0),
                        None,
                    ),
                )?;
                w.adjust_relationship(&target, actor_id, -12.0, -18.0, 3.0);
                let locale = actor_ref(w, actor_id)?.locus.locale.clone();
                w.notify(&target, format!("{me}从你手里抢走了{item_name}"));
                w.onlookers(
                    &locale,
                    &[actor_id, &target],
                    &format!("看见{me}抢走了{target_name}的{item_name}"),
                    true,
                );
                w.log(
                    EventInfo::about(actor_id, &me),
                    format!("{me}抢走了{target_name}的{item_name}"),
                );
                Ok(vec![format!("从{target_name}手里抢走了{item_name}")])
            } else {
                w.apply_state(
                    &target,
                    CharacterState::new(
                        StateKind::Wary,
                        format!("{me}抢夺未遂"),
                        minutes,
                        Some(30.0),
                        Some(actor_id.into()),
                    ),
                )?;
                w.notify(&target, format!("{me}想抢你的{item_name}，被你护住了"));
                w.log(
                    EventInfo::about(actor_id, &me),
                    format!("{me}想抢{target_name}的{item_name}，没抢到"),
                );
                Ok(vec![format!("想抢{item_name}，被{target_name}护住了")])
            }
        }
        "strike" => {
            let target = target(draft)
                .ok_or(KernelError::action("殴打缺少 target"))?
                .to_owned();
            let target_name = actor_ref(w, &target)?.name.clone();
            let heavy = param(draft, "intensity") == Some("heavy");
            // 健康机制关闭时数值冻结：殴打动作照发生，但不扣健康、不挂伤势与眩晕
            // （与推搡的把关一致）。
            let hurt = actor_ref(w, &target)?.needs.on(protocol::Need::Health);
            let lost = if hurt {
                let lost = w
                    .actor_mut(&target)
                    .needs
                    .lose_health(if heavy { 18.0 } else { 6.0 });
                w.apply_condition(
                    &target,
                    protocol::BodyConditionKind::Injury,
                    if heavy { 2.0 } else { 1.0 },
                    &format!("{me}殴打"),
                )?;
                w.apply_state(
                    &target,
                    CharacterState::new(
                        StateKind::Stunned,
                        format!("{me}殴打"),
                        minutes,
                        Some(if heavy { 3.0 } else { 1.0 }),
                        None,
                    ),
                )?;
                lost
            } else {
                0.0
            };
            w.adjust_relationship(&target, actor_id, -20.0, -25.0, 8.0);
            let locale = actor_ref(w, actor_id)?.locus.locale.clone();
            if hurt {
                w.notify(&target, format!("{me}打了你，损失健康 {lost}"));
            } else {
                w.notify(&target, format!("{me}打了你"));
            }
            w.onlookers(
                &locale,
                &[actor_id, &target],
                &format!("看见{me}殴打了{target_name}"),
                true,
            );
            w.log(
                EventInfo::about(actor_id, &me),
                format!("{me}殴打了{target_name}"),
            );
            Ok(vec![if hurt {
                format!("打了{target_name}，造成伤害 {lost}")
            } else {
                format!("打了{target_name}")
            }])
        }
        "sprint" => {
            let destination = draft
                .intent
                .locale
                .clone()
                .or_else(|| param(draft, "destination").map(str::to_owned))
                .unwrap_or_default();
            let place = w.topo.locale_name(&destination);
            w.apply_state(
                actor_id,
                CharacterState::new(StateKind::Fleeing, "快跑", minutes, Some(10.0), None),
            )?;
            if w.actor(actor_id)
                .is_some_and(|a| a.locus.locale != destination)
            {
                w.actor_mut(actor_id).locus.locale = destination.clone();
            }
            w.log(
                EventInfo::about(actor_id, &me),
                format!("{me}向{place}快跑"),
            );
            Ok(vec![format!("快速跑向{place}")])
        }
        "deceive" => {
            let target = target(draft)
                .ok_or(KernelError::action("迷惑缺少 target"))?
                .to_owned();
            let claim = param(draft, "claim").unwrap_or_default();
            w.apply_state(
                &target,
                CharacterState::new(
                    StateKind::Deceived,
                    format!("{me}的迷惑"),
                    minutes,
                    Some(3.0),
                    None,
                ),
            )?;
            w.notify(&target, format!("{me}对你说：{claim}"));
            w.actor_mut(actor_id)
                .journal
                .record(minutes, format!("对{target}说：{claim}"));
            Ok(vec!["对方暂时相信了你的说法".into()])
        }
        "hide" => {
            w.apply_state(
                actor_id,
                CharacterState::new(StateKind::Hidden, "躲藏", minutes, Some(30.0), None),
            )?;
            w.actor_mut(actor_id)
                .journal
                .record(minutes, String::from("躲进了藏身处"));
            Ok(vec!["进入躲藏状态".into()])
        }
        "threaten" => {
            let target = target(draft)
                .ok_or(KernelError::action("威胁缺少 target"))?
                .to_owned();
            let target_name = actor_ref(w, &target)?.name.clone();
            let demand = param(draft, "demand").unwrap_or_default();
            w.apply_state(
                &target,
                CharacterState::new(
                    StateKind::Wary,
                    format!("{me}的威胁"),
                    minutes,
                    Some(30.0),
                    Some(actor_id.into()),
                ),
            )?;
            w.adjust_relationship(&target, actor_id, -8.0, -12.0, 5.0);
            w.notify(&target, format!("{me}威胁你：{demand}"));
            w.log(
                EventInfo::about(actor_id, &me),
                format!("{me}威胁{target_name}：{demand}"),
            );
            Ok(vec![format!("要求{target_name}：{demand}")])
        }
        "eavesdrop" => {
            let chats = w.nearby_chats(actor_id);
            let Some(chat) = chats.first() else {
                return Err(KernelError::action("附近没有可以监听的交谈"));
            };
            let names: Vec<String> = chat
                .members
                .iter()
                .filter_map(|id| w.actor(id).map(|a| a.name.clone()))
                .collect();
            let text = format!("听到了{}的交谈", names.join("、"));
            w.actor_mut(actor_id).journal.record(minutes, text.clone());
            Ok(vec![text])
        }
        "peek" => {
            let target = target(draft)
                .ok_or(KernelError::action("窥视缺少 target"))?
                .to_owned();
            let items: Vec<String> = w
                .topo
                .props()
                .iter()
                .filter(|p| w.inventory.carried_by(&p.id, &target))
                .map(|p| p.name.clone())
                .collect();
            let text = format!(
                "看见{}带着{}",
                actor_ref(w, &target)?.name,
                items.join("、")
            );
            w.actor_mut(actor_id).journal.record(minutes, text.clone());
            Ok(vec![text])
        }
        "scout" => {
            let exits = w
                .exits(actor_id)
                .map(|list| list.into_iter().map(|e| e.to).collect::<Vec<_>>())
                .unwrap_or_default();
            let text = format!("侦察到出口：{}", exits.join("、"));
            w.actor_mut(actor_id).journal.record(minutes, text.clone());
            Ok(vec![text])
        }
        "tail" => {
            let target = target(draft)
                .ok_or(KernelError::action("尾随缺少 target"))?
                .to_owned();
            let place = w.topo.locale_name(&actor_ref(w, &target)?.locus.locale);
            let text = format!("跟到{}去了{}", actor_ref(w, &target)?.name, place);
            w.actor_mut(actor_id).journal.record(minutes, text.clone());
            Ok(vec![text])
        }
        "probe" => {
            let target = target(draft)
                .ok_or(KernelError::action("试探缺少 target"))?
                .to_owned();
            w.adjust_relationship(&target, actor_id, 1.0, 1.0, 0.0);
            let text = format!("试探了{}的口风", actor_ref(w, &target)?.name);
            w.actor_mut(actor_id).journal.record(minutes, text.clone());
            Ok(vec![text])
        }
        "spread_rumor" => {
            let target = target(draft)
                .ok_or(KernelError::action("散布传闻缺少 target"))?
                .to_owned();
            let about = param(draft, "about").unwrap_or_default();
            let target_name = actor_ref(w, &target)?.name.clone();
            w.adjust_relationship(&target, actor_id, -1.0, -2.0, 0.0);
            if let Some(about_id) = w.actor(about).map(|a| a.id.clone()).or_else(|| {
                w.actor_ids()
                    .into_iter()
                    .find(|id| w.actors[id].name == about)
            }) {
                if about_id != target && about_id != actor_id {
                    w.adjust_relationship(&target, &about_id, -5.0, -8.0, 1.0);
                }
            }
            w.notify(&target, format!("{me}向你提起关于{about}的传闻"));
            w.actor_mut(actor_id)
                .journal
                .record(minutes, format!("向{target_name}散布关于{about}的传闻"));
            Ok(vec![format!("向{target_name}散布了传闻")])
        }
        "call_for_help" => {
            w.apply_state(
                actor_id,
                CharacterState::new(StateKind::Exposed, "呼救", minutes, Some(20.0), None),
            )?;
            w.log(
                EventInfo::about(actor_id, &me),
                format!("{me}呼救：{}", param(draft, "message").unwrap_or_default()),
            );
            Ok(vec!["呼救声传了出去".into()])
        }
        "rescue" => {
            let target = target(draft)
                .ok_or(KernelError::action("救助缺少 target"))?
                .to_owned();
            if w.actor(&target).is_some_and(|a| {
                a.needs
                    .active_conditions()
                    .iter()
                    .any(|c| c.kind == protocol::BodyConditionKind::Injury)
            }) {
                w.cure_condition(&target, protocol::BodyConditionKind::Injury, "救助")?;
            }
            w.actor_mut(&target)
                .needs
                .restore(protocol::Need::Health, 20.0);
            w.adjust_relationship(&target, actor_id, 4.0, 12.0, 0.0);
            w.notify(&target, format!("{me}救助了你"));
            w.log(
                EventInfo::about(actor_id, &me),
                format!("{me}救助了{}", actor_ref(w, &target)?.name),
            );
            Ok(vec![format!("救助了{}", actor_ref(w, &target)?.name)])
        }
        "cover" => {
            let target = target(draft)
                .ok_or(KernelError::action("掩护缺少 target"))?
                .to_owned();
            w.apply_state(
                actor_id,
                CharacterState::new(StateKind::Exposed, "掩护", minutes, Some(10.0), None),
            )?;
            w.adjust_relationship(&target, actor_id, 3.0, 10.0, 0.0);
            w.log(
                EventInfo::about(actor_id, &me),
                format!("{me}掩护了{}", actor_ref(w, &target)?.name),
            );
            Ok(vec![format!("掩护了{}", actor_ref(w, &target)?.name)])
        }
        "share" => {
            let target = target(draft)
                .ok_or(KernelError::action("分享缺少 target"))?
                .to_owned();
            if let Some(item) = draft.prop_id.as_deref() {
                if w.inventory.carried_by(item, actor_id) {
                    w.inventory.seize(&mut w.topo, &mut w.props, &target, item);
                    w.refresh_inventory();
                }
            }
            w.adjust_relationship(&target, actor_id, 2.0, 6.0, 0.0);
            w.notify(&target, format!("{me}和你分享了东西或消息"));
            Ok(vec![format!("与{}分享", actor_ref(w, &target)?.name)])
        }
        "bandage" => {
            let target = target(draft).unwrap_or(actor_id).to_owned();
            if w.actor(&target).is_some_and(|a| {
                a.needs
                    .active_conditions()
                    .iter()
                    .any(|c| c.kind == protocol::BodyConditionKind::Injury)
            }) {
                w.cure_condition(&target, protocol::BodyConditionKind::Injury, "包扎")?;
            }
            w.notify(&target, format!("{me}替你包扎了伤口"));
            w.log(
                EventInfo::about(actor_id, &me),
                format!("{me}替{}包扎伤口", actor_ref(w, &target)?.name),
            );
            Ok(vec![format!("给{}包扎了伤口", actor_ref(w, &target)?.name)])
        }
        "ally" => {
            let target = target(draft)
                .ok_or(KernelError::action("结盟缺少 target"))?
                .to_owned();
            w.offer_alliance(actor_id, &target, param(draft, "terms").unwrap_or_default())?;
            Ok(vec![format!(
                "向{}提出结盟，等对方回应",
                actor_ref(w, &target)?.name
            )])
        }
        "negotiate" => {
            let target = target(draft)
                .ok_or(KernelError::action("谈判缺少 target"))?
                .to_owned();
            let terms = match (
                param(draft, "offer").filter(|v| !v.trim().is_empty()),
                param(draft, "request").filter(|v| !v.trim().is_empty()),
            ) {
                (Some(offer), Some(request)) => format!("我出{offer}，要{request}"),
                (Some(offer), None) => format!("我出{offer}"),
                (None, Some(request)) => format!("我要{request}"),
                (None, None) => String::new(),
            };
            w.offer_negotiation(actor_id, &target, &terms)?;
            Ok(vec![format!(
                "向{}提出谈判，等对方回应",
                actor_ref(w, &target)?.name
            )])
        }
        "bribe" => {
            let target = target(draft)
                .ok_or(KernelError::action("贿赂缺少 target"))?
                .to_owned();
            let item = draft
                .prop_id
                .as_deref()
                .or_else(|| param(draft, "item"))
                .ok_or(KernelError::action("贿赂缺少 item"))?;
            if !w.inventory.carried_by(item, actor_id) {
                return Err(KernelError::action("贿赂的物品不在自己身上"));
            }
            let name = w
                .topo
                .prop(item)
                .map(|p| p.name.clone())
                .unwrap_or_else(|| item.into());
            w.inventory.seize(&mut w.topo, &mut w.props, &target, item);
            w.refresh_inventory();
            w.adjust_relationship(&target, actor_id, 4.0, 6.0, 0.0);
            w.notify(&target, format!("{me}把{name}给了你，想换你的配合"));
            w.log(
                EventInfo::about(actor_id, &me),
                format!("{me}送给{}一件{name}", actor_ref(w, &target)?.name),
            );
            Ok(vec![format!(
                "把{name}送给{}，换取配合",
                actor_ref(w, &target)?.name
            )])
        }
        "promise" => {
            let target = target(draft)
                .ok_or(KernelError::action("承诺缺少 target"))?
                .to_owned();
            let content = param(draft, "content")
                .filter(|v| !v.trim().is_empty())
                .ok_or(KernelError::action("承诺缺少 content"))?;
            w.make_promise(
                actor_id,
                &target,
                content,
                param(draft, "due_clock").filter(|v| !v.trim().is_empty()),
            )
        }
        "betray" => {
            let target = target(draft)
                .ok_or(KernelError::action("背叛缺少 target"))?
                .to_owned();
            let method = param(draft, "method").unwrap_or("违约");
            w.betray_alliance(actor_id, &target, method)
        }
        "insult" => {
            let target = target(draft)
                .ok_or(KernelError::action("辱骂缺少 target"))?
                .to_owned();
            let words = param(draft, "words").unwrap_or_default();
            let target_name = actor_ref(w, &target)?.name.clone();
            w.adjust_relationship(&target, actor_id, -10.0, -14.0, 3.0);
            w.adjust_emotions_with_reason(&target, -6.0, 5.0, 0.0, "被辱骂");
            w.add_grievance(&target, actor_id, 6.0, "被辱骂");
            w.apply_state(
                &target,
                CharacterState::new(
                    StateKind::Wary,
                    format!("{me}辱骂"),
                    minutes,
                    Some(30.0),
                    Some(actor_id.into()),
                ),
            )?;
            let locale = actor_ref(w, actor_id)?.locus.locale.clone();
            w.onlookers(
                &locale,
                &[actor_id, &target],
                &format!("听见{me}辱骂{target_name}"),
                true,
            );
            w.notify(&target, format!("{me}辱骂你：{words}"));
            w.log(
                EventInfo::about(actor_id, &me),
                format!("{me}辱骂{target_name}：{words}"),
            );
            w.record_culture_with_actors(
                "violence",
                2.0,
                Some(format!("{me}当众辱骂{target_name}")),
                vec![me.clone(), target_name.clone()],
            );
            Ok(vec![format!("辱骂了{target_name}")])
        }
        "provoke" => {
            let target = target(draft)
                .ok_or(KernelError::action("挑衅缺少 target"))?
                .to_owned();
            let words = param(draft, "words").unwrap_or_default();
            let target_name = actor_ref(w, &target)?.name.clone();
            w.adjust_relationship(&target, actor_id, -6.0, -8.0, 2.0);
            w.adjust_emotions_with_reason(&target, -3.0, 4.0, 0.0, "被挑衅");
            w.add_grievance(&target, actor_id, 4.0, "被挑衅");
            w.apply_state(
                &target,
                CharacterState::new(
                    StateKind::Wary,
                    format!("{me}挑衅"),
                    minutes,
                    Some(20.0),
                    Some(actor_id.into()),
                ),
            )?;
            let locale = actor_ref(w, actor_id)?.locus.locale.clone();
            w.onlookers(
                &locale,
                &[actor_id, &target],
                &format!("{me}当众挑衅{target_name}"),
                true,
            );
            w.notify(&target, format!("{me}挑衅你：{words}"));
            w.log(
                EventInfo::about(actor_id, &me),
                format!("{me}挑衅{target_name}：{words}"),
            );
            w.record_culture_with_actors(
                "violence",
                2.0,
                Some(format!("{me}当众挑衅{target_name}")),
                vec![me.clone(), target_name.clone()],
            );
            Ok(vec![format!("挑衅了{target_name}")])
        }
        "challenge" => {
            let target = target(draft)
                .ok_or(KernelError::action("挑战缺少 target"))?
                .to_owned();
            let words = param(draft, "words").unwrap_or_default();
            let target_name = actor_ref(w, &target)?.name.clone();
            w.adjust_relationship(&target, actor_id, -8.0, -10.0, 4.0);
            w.adjust_emotions_with_reason(&target, -2.0, 5.0, 0.0, "被挑战");
            w.add_grievance(&target, actor_id, 5.0, "被挑战");
            w.apply_state(
                &target,
                CharacterState::new(
                    StateKind::Wary,
                    format!("{me}挑战"),
                    minutes,
                    Some(30.0),
                    Some(actor_id.into()),
                ),
            )?;
            let locale = actor_ref(w, actor_id)?.locus.locale.clone();
            w.onlookers(
                &locale,
                &[actor_id, &target],
                &format!("{me}向{target_name}发起挑战"),
                true,
            );
            w.notify(&target, format!("{me}向你发起挑战：{words}"));
            w.log(
                EventInfo::about(actor_id, &me),
                format!("{me}向{target_name}发起挑战"),
            );
            w.record_culture_with_actors(
                "violence",
                2.0,
                Some(format!("{me}向{target_name}发起挑战")),
                vec![me.clone(), target_name.clone()],
            );
            Ok(vec![format!("向{target_name}发起挑战")])
        }
        "extort" => {
            let target = target(draft)
                .ok_or(KernelError::action("勒索缺少 target"))?
                .to_owned();
            let demand = param(draft, "demand").unwrap_or_default();
            let target_name = actor_ref(w, &target)?.name.clone();
            w.adjust_relationship(&target, actor_id, -14.0, -18.0, 10.0);
            w.adjust_emotions_with_reason(&target, -5.0, 8.0, 0.0, "被勒索");
            w.add_grievance(&target, actor_id, 10.0, "被勒索");
            w.apply_state(
                &target,
                CharacterState::new(
                    StateKind::Wary,
                    format!("{me}勒索"),
                    minutes,
                    Some(60.0),
                    Some(actor_id.into()),
                ),
            )?;
            let locale = actor_ref(w, actor_id)?.locus.locale.clone();
            w.onlookers(
                &locale,
                &[actor_id, &target],
                &format!("{me}当众勒索{target_name}"),
                true,
            );
            w.notify(&target, format!("{me}勒索你：{demand}"));
            w.log(
                EventInfo::about(actor_id, &me),
                format!("{me}勒索{target_name}：{demand}"),
            );
            w.record_culture_with_actors(
                "violence",
                4.0,
                Some(format!("{me}当众勒索{target_name}")),
                vec![me.clone(), target_name.clone()],
            );
            Ok(vec![format!("向{target_name}勒索：{demand}")])
        }
        "manipulate" => {
            let target = target(draft)
                .ok_or(KernelError::action("挑拨缺少 target"))?
                .to_owned();
            let about = param(draft, "about").unwrap_or_default();
            let about_id = w
                .actor(about)
                .map(|a| a.id.clone())
                .or_else(|| {
                    w.actor_ids()
                        .into_iter()
                        .find(|id| w.actors[id].name == about)
                })
                .filter(|id| id != &target && id != actor_id)
                .ok_or_else(|| KernelError::action("挑拨对象不存在或不能是双方"))?;
            let target_name = actor_ref(w, &target)?.name.clone();
            let about_name = actor_ref(w, &about_id)?.name.clone();
            w.adjust_relationship(&target, &about_id, -12.0, -15.0, 2.0);
            w.adjust_relationship(&target, actor_id, 2.0, 1.0, 0.0);
            w.apply_state(
                &target,
                CharacterState::new(
                    StateKind::Wary,
                    format!("{me}挑拨"),
                    minutes,
                    Some(60.0),
                    Some(about_id.clone()),
                ),
            )?;
            w.notify(&target, format!("{me}暗中告诉你一些关于{about_name}的话"));
            w.actor_mut(actor_id)
                .journal
                .record(minutes, format!("向{target_name}挑拨{about_name}"));
            w.record_culture_with_actors(
                "scheme",
                2.0,
                Some(format!("{me}暗中挑拨{target_name}与{about_name}")),
                vec![me.clone(), target_name.clone(), about_name.clone()],
            );
            Ok(vec![format!("向{target_name}挑拨了{about_name}")])
        }
        "befriend" => {
            let target = target(draft)
                .ok_or(KernelError::action("结交缺少 target"))?
                .to_owned();
            let target_name = actor_ref(w, &target)?.name.clone();
            w.adjust_relationship(&target, actor_id, 5.0, 6.0, 0.0);
            w.adjust_relationship(actor_id, &target, 3.0, 3.0, 0.0);
            w.adjust_emotions_with_reason(&target, 2.0, -1.0, 0.0, "被示好");
            w.adjust_emotions_with_reason(actor_id, 2.0, 0.0, 0.0, "主动结交");
            w.notify(&target, format!("{me}主动向你示好"));
            w.log(
                EventInfo::about(actor_id, &me),
                format!("{me}向{target_name}示好"),
            );
            w.record_culture_with_actors(
                "care",
                1.0,
                Some(format!("{me}主动向{target_name}示好")),
                vec![me.clone(), target_name.clone()],
            );
            Ok(vec![format!("向{target_name}示好")])
        }
        "apologize" => {
            let target = target(draft)
                .ok_or(KernelError::action("道歉缺少 target"))?
                .to_owned();
            let words = param(draft, "words").unwrap_or_default();
            let target_name = actor_ref(w, &target)?.name.clone();
            w.adjust_relationship(&target, actor_id, 6.0, 8.0, -1.0);
            w.adjust_relationship(actor_id, &target, 2.0, 2.0, 0.0);
            w.adjust_emotions_with_reason(&target, 2.0, -3.0, 0.0, "被道歉");
            w.notify(&target, format!("{me}向你道歉：{words}"));
            w.log(
                EventInfo::about(actor_id, &me),
                format!("{me}向{target_name}道歉"),
            );
            w.record_culture_with_actors(
                "harmony",
                1.0,
                Some(format!("{me}向{target_name}道歉")),
                vec![me.clone(), target_name.clone()],
            );
            Ok(vec![format!("向{target_name}道歉")])
        }
        "comfort" => {
            let target = target(draft)
                .ok_or(KernelError::action("安慰缺少 target"))?
                .to_owned();
            let words = param(draft, "words").unwrap_or_default();
            let target_name = actor_ref(w, &target)?.name.clone();
            w.adjust_relationship(&target, actor_id, 4.0, 6.0, 0.0);
            w.adjust_relationship(actor_id, &target, 2.0, 2.0, 0.0);
            w.adjust_emotions_with_reason(&target, 4.0, -5.0, -3.0, "被安慰");
            w.notify(&target, format!("{me}安慰你：{words}"));
            w.log(
                EventInfo::about(actor_id, &me),
                format!("{me}安慰{target_name}"),
            );
            w.record_culture_with_actors(
                "care",
                1.0,
                Some(format!("{me}安慰{target_name}")),
                vec![me.clone(), target_name.clone()],
            );
            Ok(vec![format!("安慰了{target_name}")])
        }
        "reconcile" => {
            let target = target(draft)
                .ok_or(KernelError::action("和解缺少 target"))?
                .to_owned();
            let target_name = actor_ref(w, &target)?.name.clone();
            w.adjust_relationship(&target, actor_id, 8.0, 10.0, -3.0);
            w.adjust_relationship(actor_id, &target, 5.0, 6.0, -2.0);
            w.add_grievance(&target, actor_id, -15.0, "和解");
            w.adjust_emotions_with_reason(&target, 3.0, -4.0, 0.0, "和解");
            w.adjust_emotions_with_reason(actor_id, 2.0, -3.0, 0.0, "主动和解");
            w.notify(&target, format!("{me}向你提出和解"));
            w.log(
                EventInfo::about(actor_id, &me),
                format!("{me}与{target_name}和解"),
            );
            w.record_culture_with_actors(
                "harmony",
                2.0,
                Some(format!("{me}与{target_name}和解")),
                vec![me.clone(), target_name.clone()],
            );
            Ok(vec![format!("与{target_name}和解")])
        }
        "confess_love" => {
            let target = target(draft)
                .ok_or(KernelError::action("表白缺少 target"))?
                .to_owned();
            let words = param(draft, "words").unwrap_or_default();
            let target_name = actor_ref(w, &target)?.name.clone();
            w.adjust_relationship(actor_id, &target, 10.0, 8.0, 0.0);
            w.adjust_relationship(&target, actor_id, 4.0, 4.0, 0.0);
            w.adjust_emotions_with_reason(actor_id, 5.0, 3.0, 0.0, "表白");
            w.adjust_emotions_with_reason(&target, 2.0, 2.0, 0.0, "被表白");
            w.notify(&target, format!("{me}向你表白：{words}"));
            w.actor_mut(actor_id)
                .journal
                .record(minutes, format!("向{target_name}表白：{words}"));
            w.record_culture_with_actors(
                "courtship",
                2.0,
                Some(format!("{me}向{target_name}表白")),
                vec![me.clone(), target_name.clone()],
            );
            Ok(vec![format!("向{target_name}表白")])
        }
        "embrace" => {
            let target = target(draft)
                .ok_or(KernelError::action("拥抱缺少 target"))?
                .to_owned();
            let target_name = actor_ref(w, &target)?.name.clone();
            w.adjust_relationship(&target, actor_id, 5.0, 4.0, 0.0);
            w.adjust_relationship(actor_id, &target, 5.0, 4.0, 0.0);
            w.adjust_emotions_with_reason(&target, 3.0, -3.0, 0.0, "被拥抱");
            w.adjust_emotions_with_reason(actor_id, 3.0, -3.0, 0.0, "拥抱");
            w.notify(&target, format!("{me}拥抱了你"));
            w.log(
                EventInfo::about(actor_id, &me),
                format!("{me}拥抱{target_name}"),
            );
            w.record_culture_with_actors(
                "courtship",
                1.0,
                Some(format!("{me}拥抱{target_name}")),
                vec![me.clone(), target_name.clone()],
            );
            Ok(vec![format!("拥抱了{target_name}")])
        }
        "accept_social" => {
            let id = param(draft, "offer_id").unwrap_or_default();
            w.accept_social_offer(actor_id, id)
        }
        "reject_social" => {
            let id = param(draft, "offer_id").unwrap_or_default();
            w.reject_social_offer(actor_id, id)
        }
        "set_trap" => {
            let locale = actor_ref(w, actor_id)?.locus.locale.clone();
            let kind = param(draft, "trap_type").unwrap_or("简易陷阱");
            w.place_trap(actor_id, &locale, kind)
        }
        "sabotage" => {
            let prop = draft
                .prop_id
                .as_deref()
                .or_else(|| param(draft, "target"))
                .ok_or(KernelError::action("破坏缺少 target 或 prop_id"))?;
            w.sabotage(actor_id, prop)
        }
        "barricade" => {
            let locale = actor_ref(w, actor_id)?.locus.locale.clone();
            Ok(w.barricade(actor_id, &locale))
        }
        "ignite" => {
            let locale = actor_ref(w, actor_id)?.locus.locale.clone();
            let target = draft.prop_id.as_deref().or_else(|| param(draft, "target"));
            Ok(w.start_fire(actor_id, &locale, target))
        }
        "mark" => {
            let locale = actor_ref(w, actor_id)?.locus.locale.clone();
            let symbol = param(draft, "symbol").unwrap_or("记号");
            Ok(w.place_mark(actor_id, &locale, symbol))
        }
        _ => {
            let def = ActionDef::by_id(id)
                .ok_or_else(|| KernelError::action(format!("未知动作 {id}")))?;
            let target = target(draft).map(str::to_owned);
            if let Some(target) = target.as_deref() {
                w.notify(target, format!("{me}对你做了{}", def.verb));
                w.apply_state(
                    target,
                    CharacterState::new(
                        StateKind::Wary,
                        format!("{me}的{}", def.verb),
                        minutes,
                        Some(30.0),
                        Some(actor_id.into()),
                    ),
                )?;
            }
            match def.visibility {
                crate::action_pool::ActionVisibility::Public => w.log(
                    EventInfo::about(actor_id, &me),
                    format!("{me}使用了{}", def.verb),
                ),
                _ => {
                    w.actor_mut(actor_id)
                        .journal
                        .record(minutes, format!("使用了{}", def.verb));
                }
            }
            if id == "play_dead" {
                w.apply_state(
                    actor_id,
                    CharacterState::new(StateKind::PlayingDead, "装死", minutes, Some(30.0), None),
                )?;
            } else if id == "feint" {
                if let Some(target) = target.as_deref() {
                    w.apply_state(
                        target,
                        CharacterState::new(
                            StateKind::OffGuard,
                            "假动作",
                            minutes,
                            Some(5.0),
                            None,
                        ),
                    )?;
                }
            }
            Ok(vec![format!("{}完成", def.verb)])
        }
    }
}

impl World {
    pub(crate) fn check_semantic(&self, actor_id: &str, draft: &ActionDraft) -> Result<Intent> {
        check(self, actor_id, draft)
    }

    pub(crate) fn finish_semantic(
        &mut self,
        actor_id: &str,
        draft: &ActionDraft,
    ) -> Result<Vec<String>> {
        finish(self, actor_id, draft)
    }
}
