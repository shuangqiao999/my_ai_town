//! 村民模型请求的并发池：建在 tasks::TaskPool 上，结果经通道交回主循环。
//! 任务携带发出时的模型配置，工作线程不读取或修改世界。
use crate::llm::{post_completion, LlmTarget};
use crate::tasks::TaskPool;
use agent::{
    completion::{self, ModelError},
    conversation::{ModelReply, Role, ToolCall},
    runtime::{AgentRequest, RuntimeState},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{sync_channel, Receiver, SyncSender},
        Arc,
    },
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy, Default)]
pub struct WorkerPoolStats {
    pub interactive_active: u64,
    pub interactive_queued: u64,
    pub growth_active: u64,
    pub growth_queued: u64,
}

/// 旧存档还带着已删掉的工具协议字段（`protocol`），读入时忽略。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentSave {
    pub runtime: RuntimeState,
}

pub struct Work {
    pub request: AgentRequest,
    pub target: LlmTarget,
}
pub struct WorkResult {
    pub actor: String,
    pub id: u64,
    pub epoch: u64,
    pub reply: Result<ModelReply, ModelError>,
    pub latency_ms: u64,
}
/// 最多 `concurrency` 个请求同时在途、`concurrency` 个排队；满了由调用方按未发出处理。
/// 交互决策使用独立线程池，成长反思使用保留的低优先级线程池，避免后者的长请求挤占前者。
pub struct WorkerPool {
    interactive: TaskPool,
    growth: Option<TaskPool>,
    interactive_active: Arc<AtomicUsize>,
    interactive_queued: Arc<AtomicUsize>,
    growth_active: Arc<AtomicUsize>,
    growth_queued: Arc<AtomicUsize>,
    finished: SyncSender<WorkResult>,
    pub results: Receiver<WorkResult>,
    /// 固定回复模式：等这么久后回一条固定回复，不连模型。
    mock_delay: Option<Duration>,
}

impl WorkerPool {
    pub fn new(concurrency: usize, mock_delay: Option<Duration>) -> Self {
        assert!((1..=16).contains(&concurrency));
        let (finished, results) = sync_channel(concurrency * 2);
        let growth_workers = if concurrency >= 4 {
            (concurrency / 4).max(1)
        } else {
            0
        };
        let interactive_workers = concurrency - growth_workers;
        Self {
            interactive: TaskPool::new(interactive_workers, concurrency),
            growth: (growth_workers > 0).then(|| TaskPool::new(growth_workers, concurrency)),
            interactive_active: Arc::new(AtomicUsize::new(0)),
            interactive_queued: Arc::new(AtomicUsize::new(0)),
            growth_active: Arc::new(AtomicUsize::new(0)),
            growth_queued: Arc::new(AtomicUsize::new(0)),
            finished,
            results,
            mock_delay,
        }
    }

    /// 交互池/成长池的当前在途与排队数，供消耗页和诊断观察成长池积压。
    pub fn stats(&self) -> WorkerPoolStats {
        let load = |value: &AtomicUsize| value.load(Ordering::Relaxed) as u64;
        WorkerPoolStats {
            interactive_active: load(&self.interactive_active),
            interactive_queued: load(&self.interactive_queued),
            growth_active: load(&self.growth_active),
            growth_queued: load(&self.growth_queued),
        }
    }

    /// 排进队列；队列满或线程不可用时返回错误，请求没有发出。
    pub fn submit(&self, work: Work) -> Result<(), ModelError> {
        let growth = growth_request(work.request.stamp.kind);
        let (active, queued) = match (growth, &self.growth) {
            (true, Some(_)) => (self.growth_active.clone(), self.growth_queued.clone()),
            _ => (
                self.interactive_active.clone(),
                self.interactive_queued.clone(),
            ),
        };
        let finished = self.finished.clone();
        let mock_delay = self.mock_delay;
        queued.fetch_add(1, Ordering::Relaxed);
        let queued_for_job = queued.clone();
        let active_for_job = active.clone();
        let job = move || {
            queued_for_job.fetch_sub(1, Ordering::Relaxed);
            active_for_job.fetch_add(1, Ordering::Relaxed);
            let start = Instant::now();
            let model_name = work.target.model.clone();
            let mut reply = match mock_delay {
                Some(delay) => {
                    std::thread::sleep(delay);
                    Ok(mock_reply(&work.request))
                }
                None => complete(&work.target, &work.request),
            };
            // 回填产出回复的模型名，运行器据此按模型区分学习信号的可信度。
            if let Ok(r) = &mut reply {
                if r.model.is_none() {
                    r.model = Some(model_name);
                }
            }
            // 主循环已经退出时没有人收结果，丢掉即可。
            let _ = finished.send(WorkResult {
                actor: work.request.actor_id,
                id: work.request.stamp.id,
                epoch: work.request.stamp.epoch,
                reply,
                latency_ms: start.elapsed().as_millis() as u64,
            });
            active_for_job.fetch_sub(1, Ordering::Relaxed);
        };
        let pool = match (growth, &self.growth) {
            (true, Some(pool)) => pool,
            _ => &self.interactive,
        };
        let result = pool.submit(job);
        if result.is_err() {
            queued.fetch_sub(1, Ordering::Relaxed);
        }
        result.map_err(|_| ModelError::NotSent("模型队列已满或工作线程不可用".into()))
    }
}

/// 成长反思类请求放到低优先级池；生活决策、交谈与行动前自省优先走交互池。
fn growth_request(kind: protocol::RequestKind) -> bool {
    matches!(
        kind,
        protocol::RequestKind::PostActionReview
            | protocol::RequestKind::PostActionReviewV2
            | protocol::RequestKind::ConsolidationV2
            | protocol::RequestKind::MetaLearningReview
            | protocol::RequestKind::LessonLifecycle
            | protocol::RequestKind::Calibration
            | protocol::RequestKind::Reflection
    )
}

/// 发一次村民请求：正文与解析在 agent::completion，这里只走 HTTP。
pub fn complete(target: &LlmTarget, request: &AgentRequest) -> Result<ModelReply, ModelError> {
    let local_qwen =
        target.provider == "ollama" && target.model.to_ascii_lowercase().starts_with("qwen3.5");
    if request.stamp.kind == protocol::RequestKind::AutopilotThought {
        let body = completion::thought_request_body(request, &target.model);
        let response = post_completion(target, &body)?;
        return completion::parse_thought_reply(&response);
    }
    if request.stamp.kind == protocol::RequestKind::ActionReflection {
        if target.provider == crate::builtin::PROVIDER {
            return Ok(local_reflection_reply(request));
        }
        if local_qwen {
            let body = completion::local_action_reflection_request_body(request, &target.model);
            let response = post_completion(target, &body)?;
            return completion::parse_local_action_reflection(&response, request);
        }
        let mut body = completion::tool_request_body(request, &target.model);
        body["temperature"] = json!(0.3);
        let response = post_completion(target, &body)?;
        return completion::parse_tool_reply(&response);
    }
    if matches!(
        request.stamp.kind,
        protocol::RequestKind::PostActionReview | protocol::RequestKind::Calibration
    ) {
        if target.provider == crate::builtin::PROVIDER {
            return Ok(local_growth_reply(request));
        }
        let tool = match request.stamp.kind {
            protocol::RequestKind::PostActionReview => "submit_post_review",
            protocol::RequestKind::Calibration => "submit_calibration",
            _ => unreachable!(),
        };
        if local_qwen {
            let body = completion::local_growth_request_body(
                request,
                &target.model,
                completion::growth_schema(request.stamp.kind),
            );
            let response = post_completion(target, &body)?;
            return completion::parse_local_growth(&response, request, tool);
        }
        let mut body = completion::tool_request_body(request, &target.model);
        body["temperature"] = json!(0.3);
        let response = post_completion(target, &body)?;
        return completion::parse_tool_reply(&response);
    }
    let mut body = if local_qwen {
        completion::local_tool_request_body(request, &target.model)
    } else {
        completion::tool_request_body(request, &target.model)
    };
    // Qwen3.5 的聊天默认 presence_penalty=1.5 会惩罚反复使用同一字段与真实 ID。
    // 本地村民工具调用采用官方精确任务的采样设置；不改内置模型训练模板或其他服务商。
    // https://huggingface.co/Qwen/Qwen3.5-2B#best-practices
    if local_qwen {
        body["temperature"] = json!(0.6);
        body["top_p"] = json!(0.95);
        body["presence_penalty"] = json!(0.0);
        // 2B 在复杂工具题面下可能把整个输出额度用于思考，留下空正文。
        // 结构化决策直接输出，再由 Agent 与世界验证；不依靠模型的思考文本执行动作。
        body["reasoning_effort"] = json!("none");
    }
    let response = post_completion(target, &body)?;
    if local_qwen {
        completion::parse_local_tool_reply(&response, request)
    } else {
        completion::parse_tool_reply(&response)
    }
}

/// 内置模型不做远程自省/成长题面，但仍在本地完成结构化确认和记录，保证所有模型都能走同一条链。
fn local_reflection_reply(request: &AgentRequest) -> ModelReply {
    let body = request
        .messages
        .iter()
        .rev()
        .filter_map(|m| serde_json::from_str::<Value>(&m.content).ok())
        .find(|v| v.get("draft").is_some())
        .unwrap_or_default();
    let calls: Vec<Value> = body["draft"]["calls"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|call| {
            Some(json!({
                "action_id": call["name"].as_str()?,
                "action_params": call["arguments"].clone()
            }))
        })
        .collect();
    ModelReply {
        thought: String::new(),
        calls: vec![ToolCall {
            id: format!("local_reflection_{}", request.stamp.id),
            name: "submit_action_reflection".into(),
            arguments: json!({
                "internal_thought": body["draft"]["thought"].as_str().unwrap_or("先确认当前计划。"),
                "reflection": {
                    "self_question": "这一步是否符合当前目标？",
                    "predicted_outcome": "按当前计划继续推进。",
                    "motive": "goal",
                    "target_justification": "medium",
                    "goal_alignment": "medium",
                    "risk": "medium",
                    "risk_note": "本地模型只确认结构化草案。",
                    "alternative_considered": "无",
                    "correction_needed": false
                },
                "decision": {
                    "calls": calls,
                    "confidence": 0.8,
                    "reason": "本地确认当前计划。"
                },
                "memory_note": "",
                "evidence_used": [],
                "personality_influence": "保持当前设定。"
            }),
        }],
        usage: None,
        model: None,
    }
}

fn local_growth_reply(request: &AgentRequest) -> ModelReply {
    let body = request
        .messages
        .iter()
        .rev()
        .filter_map(|m| serde_json::from_str::<Value>(&m.content).ok())
        .find(|v| v.get("execution_result").is_some() || v.get("outcome_records").is_some())
        .unwrap_or_default();
    let (name, arguments) = if request.stamp.kind == protocol::RequestKind::Calibration {
        (
            "submit_calibration",
            json!({
                "calibration_record": {
                    "summary": "保持当前人格。",
                    "adjustments": [],
                    "personality_note": ""
                }
            }),
        )
    } else {
        (
            "submit_post_review",
            json!({
                "outcome_record": {
                    "summary": body["execution_result"].to_string(),
                    "prediction_accuracy": "unknown",
                    "goal_progress": "unknown",
                    "goal_note": "",
                    "unexpected_effects": [],
                    "lesson": "",
                    "confidence_delta": 0.0
                },
                "memory_candidate": {
                    "text": "",
                    "importance": 0.0,
                    "tags": []
                }
            }),
        )
    };
    ModelReply {
        thought: String::new(),
        calls: vec![ToolCall {
            id: format!("local_growth_{}", request.stamp.id),
            name: name.into(),
            arguments,
        }],
        usage: None,
        model: None,
    }
}

/// 仅用于离线接线验收：看一次眼前道具，然后等待；不作为真实模型行为证据。
fn mock_reply(request: &AgentRequest) -> ModelReply {
    if request.stamp.kind == protocol::RequestKind::ActionReflection {
        let body = request
            .messages
            .iter()
            .rev()
            .filter_map(|m| serde_json::from_str::<Value>(&m.content).ok())
            .find(|v| v.get("draft").is_some())
            .unwrap_or_default();
        let calls: Vec<Value> = body["draft"]["calls"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|call| {
                Some(json!({
                    "action_id": call["name"].as_str()?,
                    "action_params": call["arguments"].clone()
                }))
            })
            .collect();
        return ModelReply {
            thought: String::new(),
            calls: vec![agent::conversation::ToolCall {
                id: format!("mock_self_review_{}", request.stamp.id),
                name: "submit_action_reflection".into(),
                arguments: json!({
                    "internal_thought": body["draft"]["thought"].as_str().unwrap_or("先照原计划做。"),
                    "reflection": {
                        "self_question": "这一步和眼下的目标一致吗？",
                        "predicted_outcome": "按草案继续推进。",
                        "goal_alignment": "medium",
                        "risk": "low",
                        "risk_note": "离线接线只确认草案。",
                        "alternative_considered": "无",
                        "correction_needed": false
                    },
                    "decision": {
                        "calls": calls,
                        "confidence": 0.8,
                        "reason": "离线接线确认草案。"
                    },
                    "memory_note": ""
                }),
            }],
            usage: None,
            model: None,
        };
    }
    if let Some(task) = request
        .messages
        .iter()
        .filter_map(|m| serde_json::from_str::<Value>(&m.content).ok())
        .find(|v| v.get("reflection_task").is_some())
    {
        return ModelReply {
            thought: "离线整理接线检查。".into(),
            calls: vec![agent::conversation::ToolCall {
                id: format!("mock_reflect_{}", request.stamp.id),
                name: "reflect".into(),
                arguments: json!({
                    "through_event": task["reflection_task"]["through"],
                    "summary": "离线工具接线验证，不作为真实模型总结效果证据。",
                    "notes": [],
                }),
            }],
            usage: None,
            model: None,
        };
    }
    let observation = request
        .messages
        .iter()
        .rev()
        .find_map(|m| {
            serde_json::from_str::<Value>(&m.content)
                .ok()
                .filter(|v| v.get("observation").is_some())
        })
        .unwrap_or_default();
    let props = observation["observation"]["visible_props"].as_array();
    let (name, arguments) = if request.messages.iter().any(|m| m.role == Role::Tool) {
        (
            "wait_for",
            json!({"minutes":30,"reason":"离线接线检查已完成，等待下一次观察"}),
        )
    } else if let Some(prop) = props.and_then(|p| p.first()) {
        ("inspect", json!({"id":prop["id"]}))
    } else {
        ("observe", json!({}))
    };
    ModelReply {
        thought: "先了解身边的情况。".into(),
        calls: vec![agent::conversation::ToolCall {
            id: format!("mock_{}", request.stamp.id),
            name: name.into(),
            arguments,
        }],
        usage: None,
        model: None,
    }
}

#[cfg(test)]
mod tests {
    use super::growth_request;
    use protocol::RequestKind;

    #[test]
    fn growth_requests_use_low_priority_pool() {
        assert!(growth_request(RequestKind::PostActionReviewV2));
        assert!(growth_request(RequestKind::ConsolidationV2));
        assert!(growth_request(RequestKind::Calibration));
        assert!(!growth_request(RequestKind::Life));
        assert!(!growth_request(RequestKind::ActionReflection));
        assert!(!growth_request(RequestKind::Chat));
    }
}
