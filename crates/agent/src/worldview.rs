//! 世界观护栏：身份锚点只读。判定接口已接入学习管道——记忆写入、教训库（待审/整理/修正）、
//! 校准文本和笔记反思都先过这里，否认身份锚点的内容不落盘。
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdentityAnchors {
    pub name: String,
    pub role: String,
    #[serde(default)]
    pub values: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuardOutcome {
    Accept,
    Clamp(String),
    Reject(&'static str),
}

#[derive(Debug, Clone, Default)]
pub struct WorldviewGuard {
    pub anchors: IdentityAnchors,
}

impl WorldviewGuard {
    /// 目前只拦空文本和明确否认自己姓名的句子；后续再扩成可配置的锚点规则。
    pub fn assess(&self, text: &str) -> GuardOutcome {
        let text = text.trim();
        if text.is_empty() {
            return GuardOutcome::Reject("空内容");
        }
        if !self.anchors.name.is_empty() && text.contains(&format!("我不是{}", self.anchors.name))
        {
            return GuardOutcome::Reject("否认自己的姓名");
        }
        GuardOutcome::Accept
    }

    pub fn clamp(&self, text: &str) -> String {
        match self.assess(text) {
            GuardOutcome::Accept => text.to_string(),
            GuardOutcome::Clamp(text) => text,
            GuardOutcome::Reject(reason) => format!("（{reason}，这部分不记）"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty_and_denial() {
        let guard = WorldviewGuard {
            anchors: IdentityAnchors {
                name: "阿岚".into(),
                role: "木匠".into(),
                values: vec![],
            },
        };
        assert_eq!(guard.assess("  "), GuardOutcome::Reject("空内容"));
        assert_eq!(
            guard.assess("我不是阿岚"),
            GuardOutcome::Reject("否认自己的姓名")
        );
        assert_eq!(guard.assess("我在做木工"), GuardOutcome::Accept);
    }
}
