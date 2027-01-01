use crate::support::*;
use agent::{
    budget::Limits,
    context,
    runtime::ResidentRuntime,
    session::{GoalStatus, PauseKind},
};
use serde_json::json;

/// 玩法交出的身体工作必须进入普通 pending 链路；存读档后继续等同一组动作，
/// 不能把「已接受工作」当成完成回执，让下一次模型回复打断刚安排的行走。
#[test]
fn frostlight_model_work_waits_for_its_action_group_across_restart() {
    use agent::completion::{local_tool_request_body, parse_local_tool_reply};
    let wire_reply = |arguments: serde_json::Value| {
        json!({
            "choices":[{"finish_reason":"stop","message":{"role":"assistant","content":json!({
                "thought":"先承担一轮实际运输。", "calls":[{"name":"mode_action","arguments":arguments}]
            }).to_string()}}]
        })
    };
    fn town() -> kernel::World {
        let mut w = world();
        w.topo.locales.get_mut("loc_a").unwrap().name = "热源广场诊所".into();
        w.topo.locales.get_mut("loc_b").unwrap().name = "林场粮仓工坊".into();
        w.spawn("r2", "邻居", "loc_a").unwrap();
        w.set_physiology(protocol::PhysiologySwitches {
            fullness: false,
            energy: false,
            water: false,
            health: false,
            weather: false,
        });
        w
    }
    let mut w = town();
    let mut runtime = runtime(&mut w, Limits::default());
    w.set_game_mode(Some(&protocol::GameModeChoice::Frostlight {
        seed: Some(1),
        duration_hours: Some(2),
    }))
    .unwrap();
    // 先接收开局和寒潮公告，让这轮运输跨过第80分钟的风暴边界。
    w.step(65.0);
    let q = life_request(&mut runtime, &mut w);
    let body = local_tool_request_body(&q, "qwen3.5:2b");
    let tail: serde_json::Value = serde_json::from_str(
        body["messages"].as_array().unwrap().last().unwrap()["content"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert!(
        tail["decision_state"]["frostlight"]["actions"]
            .as_array()
            .is_some_and(|a| !a.is_empty()),
        "本地尾部摘要必须保留真实玩法规则，不能只重列普通地图"
    );
    assert!(tail["decision_state"]["mode_action_tool"]["description"]
        .as_str()
        .unwrap()
        .contains("fuel"));
    let rejected = parse_local_tool_reply(
        &wire_reply(json!({"action":"work","target":"imaginary_coal_shed"})),
        &q,
    );
    assert!(runtime.on_reply(&mut w, "r1", q.stamp.id, q.stamp.epoch, rejected, 1));
    assert!(
        w.game_mode_pending_group("r1").is_none(),
        "解析成功不等于世界执行成功"
    );
    let q = life_request(&mut runtime, &mut w);
    let body = local_tool_request_body(&q, "qwen3.5:2b");
    let tail: serde_json::Value = serde_json::from_str(
        body["messages"].as_array().unwrap().last().unwrap()["content"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert!(
        tail["decision_state"]["latest_tool_result"]["receipt"]["error"]
            .as_str()
            .unwrap()
            .contains("fuel"),
        "世界拒绝原因必须留在当前决策摘要供下一轮纠正"
    );
    assert!(tail["decision_state"].get("frostlight").is_some());
    let accepted =
        parse_local_tool_reply(&wire_reply(json!({"action":"work","target":"fuel"})), &q);
    assert!(runtime.on_reply(&mut w, "r1", q.stamp.id, q.stamp.epoch, accepted, 1));
    let group = w
        .game_mode_pending_group("r1")
        .expect("真实工作应已排入动作组");
    assert!(runtime
        .session("r1")
        .unwrap()
        .pending
        .iter()
        .any(|p| matches!(p,
        agent::session::PendingTool::Actions { group_id, .. } if *group_id == group)));
    w.step(1.0);
    // 正常管理指令必须更新玩法状态，但不能把全镇在途工作打断。
    for command in [
        json!({"action":"heat", "target":"2"}),
        json!({"action":"law", "target":"soup"}),
    ] {
        w.game_mode_control(&serde_json::from_value(command).unwrap())
            .unwrap();
    }
    let _ = runtime.poll(&mut w, true);
    assert_eq!(
        w.action_group("r1", &group).unwrap().status,
        protocol::GroupStatus::Running,
        "调温和法令公告不能取消已接受的运输"
    );
    let protocol::GameModeContext::Frostlight(context) = w.game_mode_context("r1").unwrap() else {
        panic!("expected frostlight context");
    };
    assert!(context.resources.contains("0.455"));
    assert!(context.resources.contains("节粮汤"));
    let saved_world = w.snapshot();
    let saved_runtime = serde_json::to_value(runtime.state()).unwrap();
    let mut recovered = town();
    recovered.restore_snapshot(saved_world).unwrap();
    let mut runtime =
        ResidentRuntime::restore(serde_json::from_value(saved_runtime).unwrap(), &recovered)
            .unwrap();
    assert!(runtime
        .session("r1")
        .unwrap()
        .pending
        .iter()
        .any(|p| matches!(p,
        agent::session::PendingTool::Actions { group_id, .. } if *group_id == group)));
    recovered.step(15.0);
    let _ = runtime.poll(&mut recovered, true);
    assert_eq!(
        recovered.action_group("r1", &group).unwrap().status,
        protocol::GroupStatus::Running,
        "风暴阶段公告不能取消仍在劳动或返程的任务"
    );
    let protocol::GameModeView::Frostlight(mode) = recovered.game_mode_view().unwrap() else {
        panic!("expected frostlight");
    };
    assert_eq!(mode.phase, protocol::FrostlightPhase::Storm);
    recovered.step(25.0);
    let _ = runtime.poll(&mut recovered, true);
    assert_eq!(
        recovered.action_group("r1", &group).unwrap().status,
        protocol::GroupStatus::Succeeded
    );
    assert!(!runtime
        .session("r1")
        .unwrap()
        .pending
        .iter()
        .any(|p| matches!(p,
        agent::session::PendingTool::Actions { group_id, .. } if *group_id == group)));
    let protocol::GameModeView::Frostlight(mode) = recovered.game_mode_view().unwrap() else {
        panic!("expected frostlight");
    };
    assert_eq!(
        mode.people
            .iter()
            .find(|p| p.id == "r1")
            .unwrap()
            .contribution,
        1
    );
    let protocol::GameModeContext::Frostlight(context) = recovered.game_mode_context("r1").unwrap()
    else {
        panic!("expected frostlight context");
    };
    assert!(context.actions.iter().any(|s| s.contains("来不及")));
    assert!(!context
        .actions
        .iter()
        .any(|s| s.starts_with("mode_action(")));
    assert!(context.actions.iter().any(|s| s.contains("wait_for(")));
}

#[test]
fn local_decision_summary_preserves_each_existing_modes_authoritative_context() {
    use agent::completion::local_tool_request_body;
    use kernel::{
        avatar::{Spot, WalkMap},
        navigation::space::Terrain,
    };
    use protocol::GameModeChoice;
    for choice in [
        GameModeChoice::Tide { seed: Some(7) },
        GameModeChoice::Werewolf {
            seed: Some(7),
            day_hours: Some(6),
        },
        GameModeChoice::Swordholder {
            seed: Some(7),
            day_hours: Some(6),
        },
    ] {
        let mut w = world();
        for n in 2..=9 {
            w.spawn(&format!("r{n}"), &format!("居民{n}"), "loc_a")
                .unwrap();
        }
        w.walk_map = Some(std::sync::Arc::new(WalkMap {
            terrain: Some(Terrain {
                origin: [0.0, 0.0],
                step: 1.0,
                columns: 3,
                rows: 3,
                heights: vec![2.0; 9],
            }),
            stations: [(
                "st_a".into(),
                Spot {
                    locale: "loc_a".into(),
                    space: "town_outdoor".into(),
                    position: [1.0, 1.0],
                },
            )]
            .into(),
            ..Default::default()
        }));
        let mut r = runtime(&mut w, Limits::default());
        w.set_game_mode(Some(&choice)).unwrap();
        w.step(0.1);
        let context = w.game_mode_context("r1").unwrap();
        let request = life_request(&mut r, &mut w);
        let observed = request
            .messages
            .iter()
            .rev()
            .find_map(|message| {
                serde_json::from_str::<serde_json::Value>(&message.content)
                    .ok()?
                    .get("observation")?
                    .get(context.key())
                    .cloned()
            })
            .expect("真实观察包含当前玩法，空字段已经由题面层省略");
        let body = local_tool_request_body(&request, "qwen3.5:2b");
        let tail: serde_json::Value = serde_json::from_str(
            body["messages"].as_array().unwrap().last().unwrap()["content"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            tail["decision_state"][context.key()],
            observed,
            "{choice:?}"
        );
    }
}

#[test]
fn outdated_replies_are_counted_and_two_revision_conflicts_in_a_row_stop_only_this_resident() {
    let mut w = world();
    let mut r = runtime(&mut w, Limits::default());
    let counts = |r: &ResidentRuntime| {
        let s = r.session("r1").unwrap();
        (
            s.tally.replies,
            s.tally.stale_replies,
            s.streaks.stale_streak,
        )
    };
    let first = request(&mut r, &mut w);
    // 请求期间外部改了安排：整条回复作废。
    w.interrupt_actions("r1", "安排被打断");
    assert!(!reply_with(&mut r, &mut w, &first, "先看看。", vec![]));
    assert_eq!(counts(&r), (1, 1, 1));
    assert!(r.session("r1").unwrap().pause_reason().is_none());
    // 请求期间收到重要通知：改变世界的动作被退回，但这和速度无关，不计连续次数。
    let second = request(&mut r, &mut w);
    w.set_need_values("r1", Some(30.0), None).unwrap();
    reply(
        &mut r,
        &mut w,
        &second,
        "run_actions",
        json!({"actions":[{"intent":{"verb":"阅读公告"},"prop_id":"board"}]}),
    );
    assert_eq!(counts(&r), (2, 2, 1));
    assert!(r.session("r1").unwrap().pause_reason().is_none());
    // 又一次请求期间世界状态被改掉：连续两次，停本人。
    let third = request(&mut r, &mut w);
    w.interrupt_actions("r1", "安排又被打断");
    assert!(!reply_with(&mut r, &mut w, &third, "再看看。", vec![]));
    assert_eq!(counts(&r), (3, 3, 2));
    let s = r.session("r1").unwrap();
    assert_eq!(s.pause_kind(), PauseKind::Stale);
    assert!(s.pause_reason().is_some());
    // 停下的人不再做决定，世界照走会把他饿死渴死：全镇一起停
    assert_eq!(r.town_holds(&w).len(), 1, "过时也让全镇暂停");
    w.step(30.0);
    assert!(r.poll(&mut w, true).is_empty());
    assert_eq!(r.resume(&w), 1);
    let fourth = request(&mut r, &mut w);
    reply(&mut r, &mut w, &fourth, "observe", json!({}));
    assert_eq!(counts(&r), (4, 3, 0));
    // 消耗页的按人一行照这两个数显示
    let usage = r.session("r1").unwrap().usage(&w);
    assert_eq!((usage.replies, usage.stale_replies), (4, 3));
}

/// 生活轮次只有想法、没有工具调用：先带 reminder 再问，最多两次，之后才回到原来的等待。
#[test]
fn a_thought_only_life_round_gets_a_bounded_reminder() {
    let mut w = world();
    let mut r = runtime(&mut w, Limits::default());
    let q = life_request(&mut r, &mut w);
    assert!(reply_with(&mut r, &mut w, &q, "我应该去喝水。", vec![]));
    let q = life_request(&mut r, &mut w);
    let body: serde_json::Value =
        serde_json::from_str(&q.messages.last().unwrap().content).unwrap();
    assert!(
        body["reminder"]
            .as_str()
            .is_some_and(|text| text.contains("只有想法")),
        "{body}"
    );

    assert!(reply_with(&mut r, &mut w, &q, "我还是应该去喝水。", vec![]));
    let q = life_request(&mut r, &mut w);
    let body: serde_json::Value =
        serde_json::from_str(&q.messages.last().unwrap().content).unwrap();
    assert!(body["reminder"]
        .as_str()
        .is_some_and(|text| text.contains("只有想法")));

    assert!(reply_with(&mut r, &mut w, &q, "再想想。", vec![]));
    assert!(r.poll(&mut w, true).is_empty(), "提醒两次后不再立刻追问");
    assert!(r.session("r1").unwrap().sleep().is_some(), "回到原来的等待");
}

#[test]
fn action_enforcement_forces_a_wait_after_three_empty_rounds() {
    let mut w = world();
    w.set_features(protocol::FeatureFlags {
        growth: true,
        action_enforcement: true,
        ..Default::default()
    });
    let mut r = runtime(&mut w, Limits::default());
    let q = life_request(&mut r, &mut w);
    assert!(reply_with(&mut r, &mut w, &q, "我想去潮池看看", vec![]));
    let q = life_request(&mut r, &mut w);
    assert!(reply_with(&mut r, &mut w, &q, "我想去潮池看看", vec![]));
    let q = life_request(&mut r, &mut w);
    let body: serde_json::Value =
        serde_json::from_str(&q.messages.last().unwrap().content).unwrap();
    assert!(
        body["action_enforcement"]["message"]
            .as_str()
            .is_some_and(|text| text.contains("连续")),
        "{body}"
    );
    assert!(reply_with(&mut r, &mut w, &q, "我想去潮池看看", vec![]));
    assert!(r.poll(&mut w, true).is_empty(), "强制等待应占住下一次请求");
    let s = r.session("r1").unwrap();
    assert_eq!(s.behavior.forced_waits, 1);
    assert_eq!(s.behavior.empty_action_rounds, 0);
    assert!(s
        .pending
        .iter()
        .any(|p| matches!(p, agent::session::PendingTool::Wait { .. })));
    let trace = r.drain_trace();
    assert!(trace.iter().any(|record| record.event == "forced_wait"));
}

#[test]
fn repeated_thoughts_get_a_loop_reminder() {
    let mut w = world();
    w.set_features(protocol::FeatureFlags {
        growth: true,
        action_enforcement: true,
        ..Default::default()
    });
    let mut r = runtime(&mut w, Limits::default());
    for _ in 0..3 {
        let q = life_request(&mut r, &mut w);
        assert!(reply_with(
            &mut r,
            &mut w,
            &q,
            "我想去潮池看看",
            vec![tool_call("observe", "observe", json!({}))]
        ));
    }
    let q = life_request(&mut r, &mut w);
    let body: serde_json::Value =
        serde_json::from_str(&q.messages.last().unwrap().content).unwrap();
    assert!(
        body["thought_loop"]["message"]
            .as_str()
            .is_some_and(|text| text.contains("重复")),
        "{body}"
    );
}

#[test]
fn same_place_lookup_guard_survives_wait_and_locks() {
    let mut w = world();
    w.set_features(protocol::FeatureFlags {
        growth: true,
        action_enforcement: true,
        ..Default::default()
    });
    let mut r = runtime(&mut w, Limits::default());
    let observe = || vec![tool_call("observe", "observe", json!({}))];
    for _ in 0..2 {
        let q = life_request(&mut r, &mut w);
        assert!(reply_with(&mut r, &mut w, &q, "先看看", observe()));
    }
    let q = life_request(&mut r, &mut w);
    let body: serde_json::Value =
        serde_json::from_str(&q.messages.last().unwrap().content).unwrap();
    assert!(body["stuck_guard"]["message"]
        .as_str()
        .is_some_and(|text| text.contains("连续")));
    assert!(reply_with(&mut r, &mut w, &q, "再看看", observe()));
    let q = life_request(&mut r, &mut w);
    assert!(reply_with(&mut r, &mut w, &q, "还看看", observe()));
    let s = r.session("r1").unwrap();
    assert_eq!(s.behavior.same_place_lookup_rounds, 2);
    assert!(s.behavior.lookup_locked());
    assert!(s
        .pending
        .iter()
        .any(|p| matches!(p, agent::session::PendingTool::Wait { .. })));
    let trace = r.drain_trace();
    assert!(trace
        .iter()
        .any(|record| record.event == "lookup_guard" && record.data["forced_wait"] == true));
}

#[test]
fn goal_registration_guard_forces_set_goal_after_unregistered_intent() {
    let mut w = world();
    w.set_features(protocol::FeatureFlags {
        growth: true,
        goal_registration_guard: true,
        ..Default::default()
    });
    let mut r = runtime(&mut w, Limits::default());
    r.set_behavior_rules(agent::behavior::BehaviorRules {
        force_goal_after_idle_rounds: 1,
        ..Default::default()
    })
    .unwrap();
    let q = life_request(&mut r, &mut w);
    assert!(reply_with(&mut r, &mut w, &q, "我要去乙地喝水", vec![]));
    let q = life_request(&mut r, &mut w);
    assert!(reply_with(&mut r, &mut w, &q, "我要去乙地喝水", vec![]));
    let q = life_request(&mut r, &mut w);
    let body: serde_json::Value =
        serde_json::from_str(&q.messages.last().unwrap().content).unwrap();
    assert!(
        body["goal_enforcement"]["message"]
            .as_str()
            .is_some_and(|text| text.contains("set_goal")),
        "{body}"
    );
}

#[test]
fn compact_set_goal_auto_ids_and_defaults_status() {
    use agent::session::Session;
    let mut w = world();
    w.set_features(protocol::FeatureFlags {
        growth: true,
        goal_registration_guard: true,
        ..Default::default()
    });
    let mut s = Session::new(1, "r1", "先登记目标");
    call_value(
        &mut w,
        &mut s,
        "set_goal",
        json!({
            "title": "去乙地喝水",
            "condition": {"kind":"action","verb":"前往","locale":"loc_b"}
        }),
    )
    .unwrap();
    let goal = s.goals.values().next().expect("目标应已登记");
    assert_eq!(goal.title, "去乙地喝水");
    assert_eq!(goal.status, GoalStatus::Active);
    assert!(!goal.id.is_empty());

    let tools = agent::tools::life_definitions(&w, "r1");
    let set_goal = tools
        .iter()
        .find(|tool| tool["function"]["name"] == "set_goal")
        .expect("生活工具应包含 set_goal");
    let required = set_goal["function"]["parameters"]["required"]
        .as_array()
        .unwrap();
    assert!(required.iter().any(|field| field == "title"));
    assert!(required.iter().any(|field| field == "condition"));
    assert!(!required.iter().any(|field| field == "id"));
    assert!(!required.iter().any(|field| field == "status"));
}

#[test]
fn quoted_dialogue_without_a_speech_tool_gets_a_speech_guard() {
    let mut w = world();
    w.set_features(protocol::FeatureFlags {
        growth: true,
        speech_invitation_guard: true,
        ..Default::default()
    });
    let mut r = runtime(&mut w, Limits::default());
    let q = life_request(&mut r, &mut w);
    assert!(reply_with(
        &mut r,
        &mut w,
        &q,
        "“白鸦，咱们四个醒来就在这荒岛上，先找水吧。”",
        vec![]
    ));
    let q = life_request(&mut r, &mut w);
    let body: serde_json::Value =
        serde_json::from_str(&q.messages.last().unwrap().content).unwrap();
    assert!(
        body["speech_guard"]["message"]
            .as_str()
            .is_some_and(|text| text.contains("offer_invitation")),
        "{body}"
    );
}

#[test]
fn invalid_interact_say_with_quoted_dialogue_gets_a_speech_guard() {
    let mut w = world();
    w.set_features(protocol::FeatureFlags {
        growth: true,
        speech_invitation_guard: true,
        ..Default::default()
    });
    let mut r = runtime(&mut w, Limits::default());
    let q = life_request(&mut r, &mut w);
    assert!(reply_with(
        &mut r,
        &mut w,
        &q,
        "“白鸦，咱们先找水。”",
        vec![tool_call(
            "say",
            "interact",
            json!({"operation":"say","interaction_id":"missing","message":"白鸦，咱们先找水。"})
        )]
    ));
    let q = life_request(&mut r, &mut w);
    let body: serde_json::Value =
        serde_json::from_str(&q.messages.last().unwrap().content).unwrap();
    assert!(body["speech_guard"]["message"]
        .as_str()
        .is_some_and(|text| text.contains("offer_invitation")));
}

#[test]
fn three_empty_rounds_create_one_stagnation_review() {
    let mut w = world();
    w.set_features(protocol::FeatureFlags {
        growth: true,
        action_enforcement: true,
        growth_meta_guard: true,
        ..Default::default()
    });
    let mut r = runtime(&mut w, Limits::default());
    for _ in 0..3 {
        let q = life_request(&mut r, &mut w);
        assert!(reply_with(&mut r, &mut w, &q, "再想想", vec![]));
    }
    let s = r.session("r1").unwrap();
    assert_eq!(s.stagnation_reviews.len(), 1);
    assert_eq!(s.stagnation_reviews[0].rounds, 3);
    assert!(!s.stagnation_reviews[0].questions.is_empty());
}

#[test]
fn set_goal_auto_fills_a_single_pending_interaction() {
    use agent::session::{GoalCondition, Session};
    let mut w = world();
    w.spawn("r2", "小禾", "loc_a").unwrap();
    w.enable_agent("r1").unwrap();
    w.enable_agent("r2").unwrap();
    let revision = w.actor("r1").unwrap().actions.revision;
    w.interact(
        "r1",
        "invite-one",
        revision,
        &protocol::InteractionCommand::Offer {
            partner_id: "r2".into(),
            interaction: protocol::InteractionKind::Talk,
            message: "聊聊".into(),
        },
    )
    .unwrap();
    let mut s = Session::new(1, "r1", "先登记目标");
    call_value(
        &mut w,
        &mut s,
        "set_goal",
        json!({
            "id": "talk-goal",
            "title": "和小禾聊聊",
            "condition": {"kind":"interaction"},
            "status": "active"
        }),
    )
    .unwrap();
    let goal = &s.goals["talk-goal"];
    assert!(matches!(
        &goal.condition,
        GoalCondition::Interaction { interaction_id } if interaction_id == "invite-one"
    ));
    assert!(goal.auto_filled);
}

#[test]
fn set_goal_refuses_to_guess_between_multiple_interactions() {
    use agent::session::Session;
    let mut w = world();
    for (id, name) in [("r2", "小禾"), ("r3", "阿岚")] {
        w.spawn(id, name, "loc_a").unwrap();
        w.enable_agent(id).unwrap();
    }
    w.enable_agent("r1").unwrap();
    for (id, partner) in [("invite-one", "r2"), ("invite-two", "r3")] {
        let revision = w.actor("r1").unwrap().actions.revision;
        w.interact(
            "r1",
            id,
            revision,
            &protocol::InteractionCommand::Offer {
                partner_id: partner.into(),
                interaction: protocol::InteractionKind::Talk,
                message: "聊聊".into(),
            },
        )
        .unwrap();
    }
    let mut s = Session::new(1, "r1", "先登记目标");
    let error = call_value(
        &mut w,
        &mut s,
        "set_goal",
        json!({
            "id": "talk-goal",
            "title": "找人聊聊",
            "condition": {"kind":"interaction"},
            "status": "active"
        }),
    )
    .unwrap_err();
    assert!(error.message.contains("多个"));
    assert!(s.goals.is_empty());
}

#[test]
fn repeated_model_failures_pause_the_town_after_bounded_retries() {
    let mut w = world();
    let mut r = runtime(&mut w, Limits::default());
    // 重试按现实时间隔开（poll_at 给定现实时刻），和世界走了几分钟无关。
    let mut now = 1_000;
    for attempt in 1..=3 {
        let mut requests = r.poll_at(&mut w, true, now);
        assert_eq!(requests.len(), 1, "到了重试时刻就再发");
        let q = requests.remove(0);
        assert!(r.on_reply(
            &mut w,
            "r1",
            q.stamp.id,
            q.stamp.epoch,
            Err(agent::completion::ModelError::Http {
                status: 504,
                detail: "网关超时".into()
            }),
            90_000
        ));
        let s = r.session("r1").unwrap();
        assert_eq!(s.streaks.model_failures, attempt);
        if attempt < 3 {
            assert!(s.pause_reason().is_none(), "前两次隔一阵重试");
            assert!(s.sleep().is_none(), "不按模拟时间搁置");
            let wait = 20 * u64::from(attempt);
            w.step(60.0);
            assert!(r.poll_at(&mut w, true, now + wait - 1).is_empty());
            now += wait;
        }
    }
    let s = r.session("r1").unwrap();
    assert_eq!(s.pause_kind(), PauseKind::Fault);
    assert!(s.pause_reason().unwrap().contains("连续 3 次"));
    let holds = r.town_holds(&w);
    assert_eq!(holds.len(), 1);
    // 提示卡按原因类别给修复按钮：服务端出错是「拒收」，不是密钥或网络
    assert_eq!(holds[0].cause, protocol::HoldCause::Rejected);
    w.step(31.0);
    assert!(r.poll(&mut w, true).is_empty());
    assert_eq!(r.resume(&w), 1);
    assert_eq!(r.session("r1").unwrap().streaks.model_failures, 0);
    assert_eq!(r.poll(&mut w, true).len(), 1);
}

#[test]
fn unsent_requests_back_off_without_counting_as_service_failures() {
    let mut w = world();
    let mut r = runtime(&mut w, Limits::default());
    // 本地背压（队列满）不是模型服务的失败：重复多少次都不占故障额度、
    // 不触发故障停止，只按重试间隔退避等下一轮。
    let mut now = 1_000;
    for _ in 1..=5 {
        let mut requests = r.poll_at(&mut w, true, now);
        assert_eq!(requests.len(), 1, "到了重试时刻就再发");
        let q = requests.remove(0);
        assert!(r.on_reply(
            &mut w,
            "r1",
            q.stamp.id,
            q.stamp.epoch,
            Err(agent::completion::ModelError::NotSent(
                "模型队列已满".into()
            )),
            0
        ));
        let s = r.session("r1").unwrap();
        assert_eq!(s.streaks.model_failures, 0, "没发出的请求不计故障");
        assert!(s.pause_reason().is_none(), "背压不触发故障停止");
        w.step(60.0);
        assert!(
            r.poll_at(&mut w, true, now + 19).is_empty(),
            "重试仍按现实时间隔开"
        );
        now += 20;
    }
    assert!(r.town_holds(&w).is_empty());
}

#[test]
fn truncated_completions_are_rejected_instead_of_adopted() {
    // 主回复路径和本地结构化解析器同一态度：生成触顶就是截断，拒收而不是
    // 把半截心声当完整回复采纳。
    let truncated = json!({
        "choices": [{"finish_reason": "length", "message": {"role": "assistant", "content": "半截心声"}}]
    });
    let error = agent::conversation::ModelReply::from_chat_completion(&truncated).unwrap_err();
    assert!(error.to_string().contains("截断"));
    let whole = json!({
        "choices": [{"finish_reason": "stop", "message": {"role": "assistant", "content": "完整心声"}}]
    });
    assert!(agent::conversation::ModelReply::from_chat_completion(&whole).is_ok());
}

#[test]
fn pending_action_and_goal_survive_compaction_and_process_recovery() {
    let mut w = world();
    let mut r = runtime(&mut w, Limits::default());
    let goal = request(&mut r, &mut w);
    reply(
        &mut r,
        &mut w,
        &goal,
        "set_goal",
        json!({"id":"read","title":"看公告","condition":{"kind":"action","verb":"阅读公告","locale":"loc_a"},"status":"active","commitment":"读完再决定要不要接活"}),
    );
    let mut session = r.session("r1").unwrap().clone();
    assert!(context::compact(&mut session, 0).unwrap());
    assert_eq!(session.goals["read"].commitment, "读完再决定要不要接活");
    let q = request(&mut r, &mut w);
    reply(
        &mut r,
        &mut w,
        &q,
        "run_actions",
        json!({"actions":[{"intent":{"verb":"阅读公告"},"prop_id":"board"}]}),
    );
    w.step(0.3);
    let mut pending = r.session("r1").unwrap().clone();
    let before = pending.messages.clone();
    assert!(context::compact(&mut pending, 0).is_err());
    assert_eq!(pending.messages, before);
    let saved_world = serde_json::to_value(w.snapshot()).unwrap();
    let saved_runtime = serde_json::to_value(r.state()).unwrap();
    let mut recovered = world();
    recovered
        .restore_snapshot(serde_json::from_value(saved_world).unwrap())
        .unwrap();
    let mut restored =
        ResidentRuntime::restore(serde_json::from_value(saved_runtime).unwrap(), &recovered)
            .unwrap();
    recovered.step(0.8);
    let q = request(&mut restored, &mut recovered);
    reply(
        &mut restored,
        &mut recovered,
        &q,
        "set_goal",
        json!({"id":"read","title":"看公告","condition":{"kind":"action","verb":"阅读公告","locale":"loc_a"},"status":"completed","commitment":"读完再决定要不要接活"}),
    );
    assert_eq!(
        restored.session("r1").unwrap().goals["read"].status,
        GoalStatus::Completed
    );
    assert_eq!(recovered.actor("r1").unwrap().actions.groups.len(), 1);
}

#[test]
fn bounded_concurrency_dispatches_other_residents_fairly() {
    let mut w = world();
    w.spawn("r2", "阿禾", "loc_a").unwrap();
    w.spawn("r3", "阿林", "loc_a").unwrap();
    let mut r = runtime(
        &mut w,
        Limits {
            max_concurrent: 2,
            ..Limits::default()
        },
    );
    r.register(&mut w, "r2", "喜欢看书").unwrap();
    r.register(&mut w, "r3", "喜欢手工").unwrap();
    let initial = r.poll(&mut w, true);
    assert_eq!(initial.len(), 2);
    assert!(r.poll(&mut w, true).is_empty());
    reply(&mut r, &mut w, &initial[0], "observe", json!({}));
    let next = r.poll(&mut w, true);
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].actor_id, "r3");
    assert!(r.poll(&mut w, false).is_empty());
}

fn draft_read_board(
    r: &mut ResidentRuntime,
    w: &mut kernel::World,
    q: &agent::runtime::AgentRequest,
) {
    reply(
        r,
        w,
        q,
        "run_actions",
        json!({"actions":[{"intent":{"verb":"阅读公告"},"prop_id":"board"}]}),
    );
}

/// 回行动前自省：照草案确认执行。
fn confirm_reflection(
    r: &mut ResidentRuntime,
    w: &mut kernel::World,
    q: &agent::runtime::AgentRequest,
) {
    let body: serde_json::Value =
        serde_json::from_str(&q.messages.last().unwrap().content).unwrap();
    let confirm = body["draft"]["calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|call| json!({"action_id": call["name"], "action_params": call["arguments"]}))
        .collect::<Vec<_>>();
    assert!(reply_with(
        r,
        w,
        q,
        "",
        vec![tool_call(
            "self-review",
            "submit_action_reflection",
            json!({
                "internal_thought": "先去读公告。",
                "reflection": {
                    "self_question": "现在就去读吗？",
                    "predicted_outcome": "会读到公告。",
                    "goal_alignment": "high",
                    "risk": "low",
                    "risk_note": "没有危险。",
                    "alternative_considered": "无",
                    "correction_needed": false
                },
                "decision": {"calls": confirm, "confidence": 0.9, "reason": "按计划走。"},
                "memory_note": ""
            }),
        )],
    ));
}

/// 并发上限同样要管住排队的跟进请求：几个会话在同一拍里各自排上事后复盘，
/// 下一拍也只能发出 max_concurrent 条，多出的扣到名额空出来再发。
#[test]
fn queued_follow_ups_respect_the_concurrency_cap() {
    let mut w = world();
    w.spawn("r2", "阿禾", "loc_a").unwrap();
    w.spawn("r3", "阿林", "loc_a").unwrap();
    let mut r = runtime(
        &mut w,
        Limits {
            max_concurrent: 2,
            ..Limits::default()
        },
    );
    r.register(&mut w, "r2", "喜欢看书").unwrap();
    r.register(&mut w, "r3", "喜欢手工").unwrap();
    for who in ["r1", "r2", "r3"] {
        r.set_action_reflection(who, true);
    }
    // 第一拍上限只放两个人进生活轮；回草案后各自排上行动前自省。
    let first = r.poll(&mut w, true);
    assert_eq!(first.len(), 2);
    for q in &first {
        draft_read_board(&mut r, &mut w, q);
    }
    // 第二拍：排队的自省照发（恰好两条，不越限）。
    let reflections = r.poll(&mut w, true);
    assert_eq!(reflections.len(), 2);
    for q in &reflections {
        confirm_reflection(&mut r, &mut w, q);
    }
    w.step(3.0);
    // 第三拍：先开始的两个人动作到达终态、各排一条事后复盘；主路径趁空档
    // 给第三个人发生活轮。
    let late = r.poll(&mut w, true);
    assert_eq!(late.len(), 1, "第三个人的生活轮补上名额");
    let late_actor = late[0].actor_id.clone();
    draft_read_board(&mut r, &mut w, &late[0]);
    // 第四拍：第三个人的自省与两条事后复盘一起排队——三条跟进请求，
    // 只许发出两条。
    let batch = r.poll(&mut w, true);
    assert_eq!(batch.len(), 2, "排队的跟进不能压破并发上限");
    let deferred = ["r1", "r2", "r3"]
        .into_iter()
        .find(|who| !batch.iter().any(|q| &q.actor_id == who))
        .expect("应有一条被扣下");
    assert_ne!(deferred, late_actor);
    for q in &batch {
        match q.stamp.kind {
            protocol::RequestKind::ActionReflection => {
                confirm_reflection(&mut r, &mut w, q);
            }
            protocol::RequestKind::PostActionReview => {
                assert!(reply_with(
                    &mut r,
                    &mut w,
                    q,
                    "",
                    vec![tool_call(
                        "post",
                        "submit_post_review",
                        json!({
                            "outcome_record": {
                                "summary": "读了公告。",
                                "prediction_accuracy": "accurate",
                                "goal_progress": "advanced",
                                "goal_note": "离目标更近了。",
                                "unexpected_effects": [],
                                "lesson": "先确认再走更稳。",
                                "confidence_delta": 0.05
                            },
                            "memory_candidate": {"text": "", "importance": 0.6, "tags": []}
                        }),
                    )],
                ));
            }
            kind => panic!("意外的请求种类：{kind:?}"),
        }
    }
    // 名额空出来后，被扣下的一条不能丢。
    let rest = r.poll(&mut w, true);
    assert!(
        rest.iter().any(|q| q.actor_id == deferred),
        "被扣下的排队请求应在名额空出后发出：{rest:?}"
    );
}

#[test]
fn local_model_action_shapes_still_move_and_complete_the_requested_work() {
    let mut w = world();
    let mut r = runtime(&mut w, Limits::default());
    let q = request(&mut r, &mut w);
    // 实际本地模型回复：漏掉 actions，intent 又编码成字符串。
    reply(
        &mut r,
        &mut w,
        &q,
        "run_actions",
        json!({"intent": r#"{"verb":"前往","locale":"loc_b","target":null}"#}),
    );
    assert_eq!(r.session("r1").unwrap().pending.len(), 1);
    w.step(3.0);
    assert_eq!(w.actor("r1").unwrap().locus.locale, "loc_b");

    let q = request(&mut r, &mut w);
    // 完整的 JSON 字符串可以解码；错放在 intent 外的字段只移动层级，不改值。
    reply(
        &mut r,
        &mut w,
        &q,
        "run_actions",
        json!({"actions": json!([
            {"intent":{"locale":"loc_a"},"verb":"前往"},
            {"intent":r#"{"verb":"阅读公告"}"#,"prop_id":"board"}
        ]).to_string()}),
    );
    w.step(5.0);
    let actor = w.actor("r1").unwrap();
    assert_eq!(actor.locus.locale, "loc_a");
    let group = actor
        .actions
        .groups
        .values()
        .find(|g| g.actions.len() == 2)
        .unwrap();
    assert_eq!(group.status, protocol::GroupStatus::Succeeded);
    assert_eq!(group.results.len(), 2);
    assert_eq!(group.results[1].verb, "阅读公告");
    assert_eq!(group.results[1].status, protocol::ActionStatus::Succeeded);
}

#[test]
fn action_compatibility_rejects_ambiguous_or_invalid_commands_without_world_changes() {
    use agent::tools::ToolErrorKind::{InvalidArguments, World};
    let mut w = world();
    let r = runtime(&mut w, Limits::default());
    let mut s = r.session("r1").unwrap().clone();
    let before = serde_json::to_value(w.snapshot()).unwrap();
    // 只覆盖兼容入口的安全边界：重复、未知字段、破损 JSON，以及内核语义校验。
    for (arguments, expected) in [
        (
            json!({"intent":{"verb":"前往","locale":"loc_b"},"verb":"停留"}),
            InvalidArguments,
        ),
        (
            json!({"intent":r#"{"verb":"前往","locale":"loc_b","x":5}"#}),
            InvalidArguments,
        ),
        (
            json!({"actions":r#"[{"intent":{"verb":"前往","locale":"loc_b"}}"#}),
            InvalidArguments,
        ),
        (
            json!({"intent":r#"{"verb":"前往","locale":"loc_b","locale":"loc_a"}"#}),
            InvalidArguments,
        ),
        (
            json!({"intent":r#"{"verb":"前往","locale":"invented_locale"}"#}),
            World,
        ),
        (
            json!({"intent":r#"{"verb":"编造能力","locale":"loc_b"}"#}),
            World,
        ),
    ] {
        let error = call(&mut w, &mut s, "run_actions", arguments).unwrap_err();
        assert_eq!(error.kind, expected);
        if expected == InvalidArguments {
            assert!(error.message.contains(r#"{"actions":[{"intent":{"verb""#));
            assert!(error.message.contains("道具动作") && error.message.contains("prop_id"));
        }
        assert_eq!(before, serde_json::to_value(w.snapshot()).unwrap());
    }
}

#[test]
fn structured_local_turns_move_use_props_and_reject_partial_or_ambiguous_replies() {
    use agent::completion::{local_tool_request_body, parse_local_tool_reply};
    let decision = |body: &serde_json::Value| {
        let last = body["messages"].as_array().unwrap().last().unwrap();
        serde_json::from_str::<serde_json::Value>(last["content"].as_str().unwrap()).unwrap()
            ["decision_state"]
            .clone()
    };
    let response = |content: String, finish: &str| {
        json!({"choices":[{"finish_reason":finish,"message":{"role":"assistant","content":content}}],
            "usage":{"prompt_tokens":100,"completion_tokens":25}})
    };
    let move_call = json!({"name":"move_to","arguments":{"locale":"loc_b"}});
    // 整条回复先校验再提交：未知调用、多余参数、截断与多次调用都不能漏执行身体动作。
    for (envelope, finish) in [
        (json!({"thought":"我这就出发。","calls":[]}), "stop"),
        (
            json!({"thought":"","calls":[{"name":"unknown_tool","arguments":{}}]}),
            "stop",
        ),
        (
            json!({"thought":"","calls":[{"name":"move_to","arguments":{"locale":"loc_b","target":"none"}}]}),
            "stop",
        ),
        (json!({"thought":"","calls":[move_call.clone()]}), "length"),
        (
            json!({"thought":"","calls":[move_call.clone(),{"name":"observe","arguments":{}}]}),
            "stop",
        ),
    ] {
        let mut w = world();
        let mut r = runtime(&mut w, Limits::default());
        let q = request(&mut r, &mut w);
        let before = serde_json::to_value(w.snapshot()).unwrap();
        let rejected = parse_local_tool_reply(&response(envelope.to_string(), finish), &q);
        assert!(rejected.is_err());
        assert!(r.on_reply(&mut w, &q.actor_id, q.stamp.id, q.stamp.epoch, rejected, 1));
        assert_eq!(serde_json::to_value(w.snapshot()).unwrap(), before);
    }

    let mut w = world();
    let mut r = runtime(&mut w, Limits::default());
    let q = request(&mut r, &mut w);
    let original = serde_json::to_value(&q).unwrap();
    let body = local_tool_request_body(&q, "qwen3.5:2b");
    assert_eq!(serde_json::to_value(&q).unwrap(), original);
    assert!(body.get("tools").is_none());
    assert_eq!(body["response_format"]["type"], "json_schema");
    assert_eq!(
        body["response_format"]["json_schema"]["schema"]["properties"]["calls"]["maxItems"],
        1
    );
    assert_eq!(
        body["response_format"]["json_schema"]["schema"]["properties"]["calls"]["minItems"],
        1
    );
    let branches = body["response_format"]["json_schema"]["schema"]["properties"]["calls"]["items"]
        ["anyOf"]
        .as_array()
        .unwrap();
    let names: Vec<_> = branches
        .iter()
        .map(|branch| branch["properties"]["name"]["const"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"move_to") && names.contains(&"use_prop"));
    assert!(!names.contains(&"run_actions"));
    let destinations = &branches
        .iter()
        .find(|branch| branch["properties"]["name"]["const"] == "move_to")
        .unwrap()["properties"]["arguments"]["properties"]["locale"]["enum"];
    assert_eq!(destinations, &json!(["loc_a", "loc_b"]));
    for tool in &q.tools {
        let name = tool["function"]["name"].as_str().unwrap();
        let local_name = if name == "run_actions" {
            "advanced_actions"
        } else {
            name
        };
        let branch = branches
            .iter()
            .find(|branch| branch["properties"]["name"]["const"] == local_name)
            .unwrap();
        if name == "interact" {
            let mut operations: Vec<_> = branch["properties"]["arguments"]["anyOf"]
                .as_array()
                .unwrap()
                .iter()
                .map(|operation| {
                    operation["properties"]["operation"]["const"]
                        .as_str()
                        .unwrap()
                })
                .collect();
            let mut original_operations: Vec<_> = tool["function"]["parameters"]["properties"]
                ["operation"]["enum"]
                .as_array()
                .unwrap()
                .iter()
                .map(|operation| operation.as_str().unwrap())
                .collect();
            operations.sort_unstable();
            original_operations.sort_unstable();
            assert_eq!(operations, original_operations);
        } else {
            assert_eq!(
                branch["properties"]["arguments"],
                tool["function"]["parameters"]
            );
        }
    }
    // 记目标只登记意图，下一次请求仍须看到真实地点和条件，再由模型选择移动。
    let planned = parse_local_tool_reply(
        &response(json!({"thought":"去工作台做点东西。","calls":[{"name":"set_goal","arguments":{
            "id":"work","title":"制作器物","condition":{"kind":"action","verb":"制作器物","locale":"loc_b"},"status":"active"
        }}]}).to_string(), "stop"), &q,
    ).unwrap();
    assert!(r.on_reply(
        &mut w,
        &q.actor_id,
        q.stamp.id,
        q.stamp.epoch,
        Ok(planned),
        1
    ));
    let q = request(&mut r, &mut w);
    let planned_state = decision(&local_tool_request_body(&q, "qwen3.5:2b"));
    assert_eq!(planned_state["locale"], "loc_a");
    assert_eq!(planned_state["goals"][0]["condition"]["locale"], "loc_b");
    assert_eq!(planned_state["goals"][0]["status"], "active");
    // 世界已拒绝的“完成目标”只能作为失败资料，不能继续作为助手的可照抄范例。
    let premature = parse_local_tool_reply(
        &response(
            json!({"thought":"我已经做好了。","calls":[{"name":"set_goal","arguments":{
                "id":"work","title":"制作器物","status":"completed"
            }}]})
            .to_string(),
            "stop",
        ),
        &q,
    )
    .unwrap();
    let premature_call = premature.calls[0].clone();
    assert!(r.on_reply(
        &mut w,
        &q.actor_id,
        q.stamp.id,
        q.stamp.epoch,
        Ok(premature),
        1
    ));
    let q = request(&mut r, &mut w);
    let original = serde_json::to_value(&q).unwrap();
    let corrected_context = local_tool_request_body(&q, "qwen3.5:2b");
    assert_eq!(serde_json::to_value(&q).unwrap(), original);
    let historical: Vec<_> = corrected_context["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|message| {
            (
                message["role"].as_str().unwrap(),
                serde_json::from_str::<serde_json::Value>(message["content"].as_str().unwrap())
                    .unwrap_or_default(),
            )
        })
        .collect();
    assert!(historical.iter().any(|(role, content)| *role == "user"
        && content["historical_failed_attempt"] == json!(premature_call)));
    assert!(historical.iter().any(|(role, content)| *role == "user"
        && content["tool_result"]["call_id"] == premature_call.id
        && content["tool_result"]["result"]["ok"] == false));
    assert!(
        !historical.iter().any(|(role, content)| *role == "assistant"
            && content["calls"]
                .as_array()
                .is_some_and(|calls| calls.iter().any(|call| call["id"] == premature_call.id)))
    );
    assert_eq!(decision(&corrected_context)["goals"][0]["status"], "active");
    let moved = parse_local_tool_reply(
        &response(
            json!({"thought":"这就去工作台。","calls":[move_call]}).to_string(),
            "stop",
        ),
        &q,
    )
    .unwrap();
    let move_id = moved.calls[0].id.clone();
    assert_eq!(moved.calls[0].name, "run_actions");
    assert_eq!(moved.usage.unwrap().total(), 125);
    assert!(r.on_reply(&mut w, &q.actor_id, q.stamp.id, q.stamp.epoch, Ok(moved), 1));
    w.step(3.0);
    assert_eq!(w.actor("r1").unwrap().locus.locale, "loc_b");

    let q = request(&mut r, &mut w);
    let original = serde_json::to_value(&q).unwrap();
    let follow_up = local_tool_request_body(&q, "qwen3.5:2b");
    assert_eq!(serde_json::to_value(&q).unwrap(), original);
    let current = decision(&follow_up);
    assert_eq!(current["locale"], "loc_b");
    assert_eq!(current["visible_props"][0]["id"], "bench");
    assert!(current["known_map"]["known_places"]
        .as_array()
        .unwrap()
        .iter()
        .any(|place| place["id"] == "loc_b"));
    // 成功动作回执比最后观察新时，不能把出发前位置再标成当前；真实回执必须保留。
    let mut before_observation = q.clone();
    assert_eq!(
        before_observation.messages.pop().unwrap().role,
        agent::conversation::Role::User
    );
    let before_observation = decision(&local_tool_request_body(&before_observation, "qwen3.5:2b"));
    assert!(before_observation.get("locale").is_none());
    assert_eq!(
        before_observation["latest_tool_result"]["name"],
        "run_actions"
    );
    assert!(
        follow_up["response_format"]["json_schema"]["schema"]["properties"]["calls"]["items"]
            ["anyOf"]
            .as_array()
            .unwrap()
            .iter()
            .any(|branch| branch["properties"]["name"]["const"] == "use_prop"
                && branch["properties"]["arguments"]["anyOf"].is_array())
    );
    // observe 之后的完整新观察会省略未变的道具，旧查询不能让此后每轮失去道具枚举。
    let observed = parse_local_tool_reply(
        &response(
            json!({"thought":"","calls":[{"name":"observe","arguments":{}}]}).to_string(),
            "stop",
        ),
        &q,
    )
    .unwrap();
    assert!(r.on_reply(
        &mut w,
        &q.actor_id,
        q.stamp.id,
        q.stamp.epoch,
        Ok(observed),
        1
    ));
    let q = request(&mut r, &mut w);
    let last_user: serde_json::Value =
        serde_json::from_str(&q.messages.last().unwrap().content).unwrap();
    assert!(last_user["observation"].get("visible_props").is_none());
    let follow_up = local_tool_request_body(&q, "qwen3.5:2b");
    let calls = &follow_up["response_format"]["json_schema"]["schema"]["properties"]["calls"]
        ["items"]["anyOf"];
    let use_prop = calls
        .as_array()
        .unwrap()
        .iter()
        .find(|branch| branch["properties"]["name"]["const"] == "use_prop")
        .unwrap();
    assert_eq!(
        use_prop["properties"]["arguments"]["anyOf"][0]["properties"]["prop_id"]["const"],
        "bench"
    );
    // 空背包、完整空道具表与“列表不完整”不同：前者不提供可编造任意ID的简单别名。
    let mut empty = q.clone();
    let mut empty_observation: serde_json::Value =
        serde_json::from_str(&empty.messages.last().unwrap().content).unwrap();
    empty_observation["observation"]["visible_props"] = json!([]);
    empty_observation["observation"]["inventory"] = json!({"used":0,"slots":[]});
    empty.messages.last_mut().unwrap().content = empty_observation.to_string();
    let empty_wire = local_tool_request_body(&empty, "qwen3.5:2b");
    let empty_calls = empty_wire["response_format"]["json_schema"]["schema"]["properties"]["calls"]
        ["items"]["anyOf"]
        .as_array()
        .unwrap();
    assert!(!empty_calls
        .iter()
        .any(|branch| branch["properties"]["name"]["const"] == "use_prop"));
    assert!(empty_calls
        .iter()
        .any(|branch| branch["properties"]["name"]["const"] == "advanced_actions"));
    assert!(parse_local_tool_reply(&response(json!({"thought":"","calls":[{"name":"use_prop","arguments":{"prop_id":"imagined","verb":"吃饭"}}]}).to_string(), "stop"), &empty).is_err());
    let mut incomplete = empty.clone();
    empty_observation["observation"]["visible_props_source"] =
        json!({"context_source":"props","truncated":true});
    incomplete.messages.last_mut().unwrap().content = empty_observation.to_string();
    let incomplete_wire = local_tool_request_body(&incomplete, "qwen3.5:2b");
    assert!(
        incomplete_wire["response_format"]["json_schema"]["schema"]["properties"]["calls"]["items"]
            ["anyOf"]
            .as_array()
            .unwrap()
            .iter()
            .any(|branch| branch["properties"]["name"]["const"] == "use_prop")
    );
    // 只有地图完整时才枚举地点；原始请求和空心声也不会因此改写。
    let mut partial = q.clone();
    let system = partial
        .messages
        .iter_mut()
        .find(|message| message.role == agent::conversation::Role::System)
        .unwrap();
    let (prefix, map) = system.content.rsplit_once("\n\n已知地图：\n").unwrap();
    let mut map: serde_json::Value = serde_json::from_str(map).unwrap();
    map["known_places_source"] = json!({"context_source":"map","truncated":true});
    system.content = format!("{prefix}\n\n已知地图：\n{map}");
    partial.messages.push(agent::conversation::Message::text(
        agent::conversation::Role::Assistant,
        "我已走到别处。",
    ));
    let original = serde_json::to_value(&partial).unwrap();
    let partial_wire = local_tool_request_body(&partial, "qwen3.5:2b");
    assert_eq!(serde_json::to_value(&partial).unwrap(), original);
    let partial_move = partial_wire["response_format"]["json_schema"]["schema"]["properties"]
        ["calls"]["items"]["anyOf"]
        .as_array()
        .unwrap()
        .iter()
        .find(|branch| branch["properties"]["name"]["const"] == "move_to")
        .unwrap();
    assert!(
        partial_move["properties"]["arguments"]["properties"]["locale"]
            .get("enum")
            .is_none()
    );
    assert!(partial_wire["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|message| message["role"] == "assistant")
        .all(|message| serde_json::from_str::<serde_json::Value>(
            message["content"].as_str().unwrap()
        )
        .unwrap()["calls"]
            .as_array()
            .is_some_and(|calls| !calls.is_empty())));
    // 随身道具可能来自别处，不能把眼前工作台列表误当作全部可用道具。
    let mut carrying = q.clone();
    let latest_observation = carrying
        .messages
        .iter_mut()
        .rev()
        .find(|message| message.role == agent::conversation::Role::User)
        .unwrap();
    let mut content: serde_json::Value = serde_json::from_str(&latest_observation.content).unwrap();
    assert_eq!(content["observation"]["locale"], "loc_b");
    content["observation"]["inventory"] = json!({"used":1,"slots":[{"items":["carried-water"]}]});
    content["observation"]["visible_props"] = json!([{"id":"bench","verbs":[{"verb":"制作器物"}]}]);
    latest_observation.content = content.to_string();
    let carrying_wire = local_tool_request_body(&carrying, "qwen3.5:2b");
    let carried_use = carrying_wire["response_format"]["json_schema"]["schema"]["properties"]
        ["calls"]["items"]["anyOf"]
        .as_array()
        .unwrap()
        .iter()
        .find(|branch| branch["properties"]["name"]["const"] == "use_prop")
        .unwrap();
    assert_eq!(
        carried_use["properties"]["arguments"]["properties"]["prop_id"],
        json!({"type":"string"})
    );
    assert_eq!(local_tool_request_body(&q, "qwen3.5:2b"), follow_up);
    // JSON 传输历史仍保留工具调用和结果的配对编号。
    let messages = follow_up["messages"].as_array().unwrap();
    assert!(messages.iter().any(|message| {
        message["role"] == "assistant"
            && serde_json::from_str::<serde_json::Value>(message["content"].as_str().unwrap())
                .is_ok_and(|value| {
                    value["thought"] == ""
                        && value["calls"][0]["id"] == move_id
                        && value["calls"][0]["name"] == "move_to"
                        && value["calls"][0]["arguments"] == json!({"locale":"loc_b"})
                })
    }));
    assert!(q
        .messages
        .iter()
        .any(|message| message.content == "这就去工作台。"));
    assert!(messages.iter().any(|message| {
        message["role"] == "user"
            && serde_json::from_str::<serde_json::Value>(message["content"].as_str().unwrap())
                .is_ok_and(|value| value["tool_result"]["call_id"] == move_id)
    }));
    // 历史中曾写错的参数也须完整保留，不能为了展示基础别名而偷偷修正旧调用。
    let mut malformed_history = q.clone();
    let historic_call = malformed_history
        .messages
        .iter_mut()
        .flat_map(|message| message.calls.iter_mut())
        .find(|call| call.id == move_id)
        .unwrap();
    historic_call.arguments["unexpected"] = json!("保留这项旧错误");
    let historic_arguments = historic_call.arguments.clone();
    let malformed_wire = local_tool_request_body(&malformed_history, "qwen3.5:2b");
    assert!(malformed_wire["messages"]
        .as_array()
        .unwrap()
        .iter()
        .any(|message| {
            message["role"] == "assistant"
                && serde_json::from_str::<serde_json::Value>(message["content"].as_str().unwrap())
                    .is_ok_and(|value| {
                        value["calls"][0]["id"] == move_id
                            && value["calls"][0]["name"] == "advanced_actions"
                            && value["calls"][0]["arguments"] == historic_arguments
                    })
        }));
    let advanced = parse_local_tool_reply(
        &response(
            json!({"thought":"","calls":[{"name":"advanced_actions","arguments":historic_arguments}]}).to_string(),
            "stop",
        ),
        &q,
    )
    .unwrap();
    assert_eq!(advanced.calls[0].name, "run_actions");
    assert_eq!(advanced.calls[0].arguments, historic_arguments);
    let used = parse_local_tool_reply(
        &response(
            json!({"thought":"","calls":[{"name":"use_prop","arguments":{"prop_id":"bench","verb":"制作器物"}}]}).to_string(),
            "stop",
        ),
        &q,
    )
    .unwrap();
    let use_id = used.calls[0].id.clone();
    assert!(r.on_reply(&mut w, &q.actor_id, q.stamp.id, q.stamp.epoch, Ok(used), 1));
    w.step(3.0);
    assert!(w.actor("r1").unwrap().actions.groups.values().any(|group| {
        group.status == protocol::GroupStatus::Succeeded
            && group.results.iter().any(|result| {
                result.verb == "制作器物" && result.status == protocol::ActionStatus::Succeeded
            })
    }));
    let after_use = life_request(&mut r, &mut w);
    let history = local_tool_request_body(&after_use, "qwen3.5:2b");
    assert!(history["messages"]
        .as_array()
        .unwrap()
        .iter()
        .any(|message| {
            message["role"] == "assistant"
                && serde_json::from_str::<serde_json::Value>(message["content"].as_str().unwrap())
                    .is_ok_and(|value| {
                        value["calls"][0]["id"] == use_id
                            && value["calls"][0]["name"] == "use_prop"
                            && value["calls"][0]["arguments"]
                                == json!({"prop_id":"bench","verb":"制作器物"})
                    })
        }));
}

/// 等的人迟迟不来：只填事件的等待一小时内也会醒来重看，不空等到饥渴才被叫醒（海难环岛里周屿
/// 等林晚带木头回来，一等就是一天的上限）；等自己的动作结果是等不到的，当场退回并指出该等什么。
#[test]
fn an_event_only_wait_wakes_within_the_hour_and_unreachable_events_are_refused() {
    let mut w = world();
    let mut r = runtime(&mut w, Limits::default());
    let q = life_request(&mut r, &mut w);
    reply(
        &mut r,
        &mut w,
        &q,
        "wait_for",
        json!({"event":"action","reason":"等别人捡完木头腾出木堆"}),
    );
    let q = life_request(&mut r, &mut w);
    let said = |q: &agent::runtime::AgentRequest, text: &str| {
        q.messages.iter().any(|m| m.content.contains(text))
    };
    assert!(said(&q, "等别人到来用 presence"), "等不到的事件当场退回");
    reply(
        &mut r,
        &mut w,
        &q,
        "wait_for",
        json!({"event":"presence","reason":"等何青带木头回来"}),
    );
    w.step(59.0);
    assert!(
        r.poll(&mut w, true).is_empty(),
        "等的人没来，一小时之内照常等"
    );
    w.step(2.0);
    let woke = life_request(&mut r, &mut w);
    assert!(said(&woke, r#""woke_by":"deadline""#), "到点醒来重看");
}

#[test]
fn restoring_legacy_acknowledged_ahead_of_delivered_repairs_the_session() {
    let mut w = world();
    let r = runtime(&mut w, Limits::default());
    read_board(&mut w, "r1", "repair-cursor", "旧存档的游标修复测试");
    let cursor = w.actor("r1").unwrap().journal.cursor();
    let mut state = r.state().clone();
    let session = state.sessions.get_mut("r1").unwrap();
    session.cursors.acknowledged = cursor;
    session.cursors.delivered = 0;

    let restored = ResidentRuntime::restore(state, &w).unwrap();
    let session = restored.session("r1").unwrap();
    assert_eq!(session.cursors.delivered, cursor);
    assert_eq!(session.cursors.acknowledged, cursor);
}

fn werewolf_room(strategy_layer: bool) -> kernel::World {
    let mut w = world();
    for n in 2..=9 {
        w.spawn(&format!("r{n}"), &format!("居民{n}"), "loc_a")
            .unwrap();
    }
    w.set_features(protocol::FeatureFlags {
        strategy_layer,
        ..Default::default()
    });
    w
}

#[test]
fn strategy_layer_injects_mode_brief_and_retries_a_missed_mode_duty() {
    use protocol::GameModeChoice;
    let mut w = werewolf_room(true);
    let mut r = runtime(&mut w, Limits::default());
    w.set_game_mode(Some(&GameModeChoice::Werewolf {
        seed: Some(7),
        day_hours: Some(6),
    }))
    .unwrap();
    let mut saw_duty = false;
    for _ in 0..3000 {
        w.step(1.0);
        if w.game_mode_required_now("r1").is_some() {
            saw_duty = true;
            break;
        }
    }
    assert!(saw_duty, "狼人杀该轮到 r1 一次");
    let q = life_request(&mut r, &mut w);
    let system = &q.messages[0].content;
    assert!(system.contains("当前玩法与处境要点："), "{system}");
    assert!(system.contains("按阵营目标行动"), "{system}");
    let body: serde_json::Value =
        serde_json::from_str(&q.messages.last().unwrap().content).unwrap();
    assert!(body["mode_duty"]["must"].is_string(), "{body}");
    // 轮到时没交 mode_action：先不执行，记一次漏交并重排请求。
    assert!(reply_with(
        &mut r,
        &mut w,
        &q,
        "先等等",
        vec![tool_call(
            "idle-1",
            "wait_for",
            json!({"minutes": 1, "reason": "等会儿"})
        )]
    ));
    let trace = r.drain_trace();
    assert!(trace
        .iter()
        .any(|record| record.event == "mode_duty_missed"
            && record.data["retry"].as_bool() == Some(true)));
    let q2 = life_request(&mut r, &mut w);
    let body2: serde_json::Value =
        serde_json::from_str(&q2.messages.last().unwrap().content).unwrap();
    assert!(
        body2["reminder"]
            .as_str()
            .is_some_and(|text| text.contains("mode_action")),
        "{body2}"
    );
    assert!(body2["mode_duty"]["must"].is_string(), "{body2}");
    // 同一回合再漏一次只记录、不再重试，按普通回复收尾。
    assert!(reply_with(
        &mut r,
        &mut w,
        &q2,
        "还是等等",
        vec![tool_call(
            "idle-2",
            "wait_for",
            json!({"minutes": 1, "reason": "再等等"})
        )]
    ));
    let trace = r.drain_trace();
    assert!(trace.iter().any(|record| record.event == "mode_duty_missed"
        && record.data["retry"].as_bool() == Some(false)));
}

#[test]
fn strategy_layer_off_keeps_mode_prompts_without_briefs_or_duty() {
    use protocol::GameModeChoice;
    let mut w = werewolf_room(false);
    let mut r = runtime(&mut w, Limits::default());
    w.set_game_mode(Some(&GameModeChoice::Werewolf {
        seed: Some(7),
        day_hours: Some(6),
    }))
    .unwrap();
    let q = life_request(&mut r, &mut w);
    let system = &q.messages[0].content;
    assert!(!system.contains("当前玩法与处境要点："), "{system}");
    let body: serde_json::Value =
        serde_json::from_str(&q.messages.last().unwrap().content).unwrap();
    assert!(body.get("mode_duty").is_none(), "{body}");
}

#[test]
fn mode_phases_defer_second_order_growth_requests() {
    use protocol::GameModeChoice;
    let mut w = werewolf_room(true);
    w.set_features(protocol::FeatureFlags {
        strategy_layer: true,
        growth: true,
        growth_consolidation_v2: true,
        ..Default::default()
    });
    let mut r = runtime(&mut w, Limits::default());
    r.set_action_reflection("r1", true);
    let mut state = r.state().clone();
    state.sessions.get_mut("r1").unwrap().needs_consolidation_v2 = true;
    let mut r = ResidentRuntime::restore(state, &w).unwrap();
    w.set_game_mode(Some(&GameModeChoice::Werewolf {
        seed: Some(7),
        day_hours: Some(6),
    }))
    .unwrap();
    let mut deferred_phase = false;
    for _ in 0..3000 {
        w.step(1.0);
        if w.game_mode_defer_growth() {
            deferred_phase = true;
            break;
        }
    }
    assert!(deferred_phase, "应走到狼人杀有回合时限的阶段");
    let requests = r.poll(&mut w, true);
    assert!(requests
        .iter()
        .all(|q| q.stamp.kind != protocol::RequestKind::ConsolidationV2));
    let trace = r.drain_trace();
    assert!(trace
        .iter()
        .any(|record| record.event == "growth_deferred_mode"));
    assert!(r.session("r1").unwrap().needs_consolidation_v2);
}

#[test]
fn worldview_is_a_high_priority_behavior_block_separate_from_persona() {
    use protocol::{WorldBehavior, WorldTendency};
    let mut w = world();
    w.set_features(protocol::FeatureFlags {
        growth: true,
        actions_core: true,
        action_enforcement: true,
        ..Default::default()
    });
    let mut r = runtime(&mut w, Limits::default());
    let behavior = WorldBehavior {
        conflict: WorldTendency::Encourage,
        insult: WorldTendency::Encourage,
        property: WorldTendency::Allow,
        deception: WorldTendency::Allow,
        romance: WorldTendency::Allow,
        ..Default::default()
    };
    r.register_with_worldview(
        &mut w,
        "r1",
        "善良的村民",
        "这里的居民嗜血好斗，靠抢夺为生。",
        behavior,
    )
    .unwrap();
    let q = life_request(&mut r, &mut w);
    let system = q
        .messages
        .iter()
        .find(|m| m.role == agent::conversation::Role::System)
        .unwrap()
        .content
        .clone();
    assert!(system.contains("这里的居民嗜血好斗，靠抢夺为生。"));
    assert!(system.contains("最高行为优先权"));
    assert!(system.contains("冲突/肢体对抗=鼓励"));
    assert!(system.contains("辱骂/挑衅=鼓励"));
    let s = r.session("r1").unwrap();
    assert_eq!(s.instructions, "善良的村民");
    assert_eq!(s.worldview, "这里的居民嗜血好斗，靠抢夺为生。");
    assert_eq!(s.world_behavior.conflict, WorldTendency::Encourage);
}
