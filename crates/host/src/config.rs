//! 配置持久化：服务商与模型选择（providers.json，可进 git）+
//! 密钥（credentials.json，0600、gitignore）+ 这台设备的偏好（preferences.json）。**密钥永不混入前者**
//! ——保存前扫描整份配置拒绝明文密钥字段（参照老项目 TownProviderConfigStore
//! 的扫描器与隔离导出测试）。文件不存在等于空配置；存在但损坏时读取报错、写入拒绝覆盖。

use crate::{persistence::atomic_write, HostError};
use protocol::{ActiveModelChoice, ModelChoice, ProviderConfigMsg};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{collections::BTreeMap, io, path::Path};

/// 文件行直接复用线上类型（同一形状：id/name/base_url；没有密钥字段）。
pub type ActiveModel = ActiveModelChoice;
pub type ProviderEntry = ProviderConfigMsg;

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct ProvidersFile {
    /// 居民 → 服务商 + 模型（P3 只有阿树；结构按每居民设计，批量界面留 P4）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<ActiveModel>,
    #[serde(default)]
    pub providers: Vec<ProviderEntry>,
    /// 玩法/关键请求可选的策略模型；未配置或服务不可用时回退居民自己绑定的模型。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strategy: Option<ModelChoice>,
}

pub type Credentials = BTreeMap<String, String>;

/// 明文密钥扫描：配置文件里任何疑似凭据的字段名或取值都拒绝落盘。
fn contains_secret(v: &serde_json::Value) -> bool {
    match v {
        serde_json::Value::Object(map) => map.iter().any(|(k, val)| {
            let k = k.to_lowercase();
            k.contains("key") || k.contains("secret") || k.contains("token") || contains_secret(val)
        }),
        serde_json::Value::Array(a) => a.iter().any(contains_secret),
        serde_json::Value::String(s) => s.starts_with("sk-") || s.starts_with("Bearer "),
        _ => false,
    }
}

/// 不存在才是空配置；存在但读不出或解析失败都是错误，带上文件路径。
fn load_json<T: DeserializeOwned + Default>(path: &str) -> Result<T, HostError> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text)
            .map_err(|e| HostError::Config(format!("配置文件 {path} 损坏，原文件已保留：{e}"))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(HostError::Config(format!("读取配置文件 {path} 失败：{e}"))),
    }
}

pub fn load_providers(path: &str) -> Result<ProvidersFile, HostError> {
    load_json(path)
}

/// 配置写成缩进的 JSON 并原子替换。
fn write_json<T: Serialize>(path: &str, value: &T) -> Result<(), HostError> {
    let text = serde_json::to_string_pretty(value)
        .map_err(|e| HostError::Config(format!("编码配置文件 {path} 失败：{e}")))?;
    atomic_write(Path::new(path), text.as_bytes())
}

/// 磁盘上的文件若已损坏，拒绝覆盖，不把用户手改坏的配置悄悄换掉。
pub fn save_providers(path: &str, f: &ProvidersFile) -> Result<(), HostError> {
    load_providers(path)?;
    let v = serde_json::to_value(f)
        .map_err(|e| HostError::Config(format!("编码配置文件 {path} 失败：{e}")))?;
    if contains_secret(&v) {
        return Err(HostError::Config(
            "配置里出现疑似明文密钥，拒绝保存（密钥只进 credentials.json）".into(),
        ));
    }
    write_json(path, &v)
}

pub fn load_credentials(path: &str) -> Result<Credentials, HostError> {
    load_json(path)
}

/// 跟着这台设备的偏好（preferences.json，路径见 Application::preferences_path）。没拨过的项不写，
/// 按应用配置的缺省；不认识的项原样留着。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Preferences {
    /// Agent 轨迹日志记不记完整题面（见 agent_trace.rs）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trace_full_prompts: Option<bool>,
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
}

pub fn load_preferences(path: &str) -> Result<Preferences, HostError> {
    load_json(path)
}

pub fn save_preferences(path: &str, p: &Preferences) -> Result<(), HostError> {
    load_preferences(path)?;
    write_json(path, p)
}

pub fn save_credentials(path: &str, c: &Credentials) -> Result<(), HostError> {
    load_credentials(path)?;
    write_json(path, c)
}

/// 人设是散文，密钥没有理由出现在这里。
pub fn check_no_secret(text: &str) -> Result<(), HostError> {
    let leaky = text
        .split(|c: char| {
            c.is_whitespace()
                || c.is_ascii_punctuation() && c != '-' && c != '_'
                || "：，。；！？、（）【】「」“”‘’…".contains(c)
        })
        .any(|t| (t.starts_with("sk-") && t.len() > 10) || t.starts_with("Bearer"));
    if leaky {
        return Err(HostError::Config(
            "人设文本里出现疑似明文密钥，拒绝保存".into(),
        ));
    }
    Ok(())
}

/// 界面与配置回读只见掩码：sk-3…8905 形态。
pub fn mask(key: &str) -> String {
    let n = key.chars().count();
    if n <= 8 {
        return "＊＊＊".into();
    }
    let head: String = key.chars().take(4).collect();
    let tail: String = key.chars().skip(n - 4).collect();
    format!("{head}…{tail}")
}

/// 读需求规则文件；缺失或格式错误由启动流程退出。
pub fn load_need_rules(path: &str) -> Result<protocol::NeedRules, HostError> {
    let json = std::fs::read_to_string(path)
        .map_err(|e| HostError::Config(format!("读取需求规则 {path} 失败：{e}")))?;
    protocol::NeedRules::parse(&json).map_err(|e| HostError::Config(format!("{path}：{e}")))
}

/// 去掉 JSON 文本里的 `//` 行注释与 `/* */` 块注释，供手写用途说明用（serde_json 不认注释）。
/// 字符串里的内容原样保留——端点里的 `//`、转义引号都不受影响；
/// 未闭合的块注释一直删到结尾，交给 serde_json 报错。
pub fn strip_json_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if c == '\\' {
                if let Some(escaped) = chars.next() {
                    out.push(escaped);
                }
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        match c {
            '"' => {
                in_string = true;
                out.push(c);
            }
            // 行注释：删到行尾，换行本身留着。
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        out.push(c);
                        break;
                    }
                }
            }
            // 块注释：删到 `*/` 为止；补一个空格，免得两侧的记号粘在一起。
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                while let Some(c) = chars.next() {
                    if c == '*' && chars.peek() == Some(&'/') {
                        chars.next();
                        break;
                    }
                }
                out.push(' ');
            }
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 隔离导出测试（参照老项目）：明文密钥不得进 providers.json。
    #[test]
    fn plaintext_key_rejected_in_providers_file() {
        let mut f = ProvidersFile::default();
        f.providers.push(ProviderEntry {
            id: "deepseek".into(),
            name: "DeepSeek".into(),
            base_url: "sk-abcdef1234567890".into(), // 误把密钥填进端点
            model: String::new(),
        });
        let dir = std::env::temp_dir().join(format!("ai-town-cfg-{}", std::process::id()));
        let path = dir.join("providers.json");
        let err = save_providers(path.to_str().unwrap(), &f).unwrap_err();
        assert!(matches!(err, HostError::Config(_)), "{err}");
        assert!(!path.exists());
    }

    #[test]
    fn json_comments_stripped_outside_strings() {
        let text = r#"{
  // 行注释
  "url": "https://example.com//path", // 行尾注释
  "note": "里边的 // 不是注释 /* 也不是 */",
  /* 块
     注释 */
  "on": true
}"#;
        let stripped = strip_json_comments(text);
        let value: serde_json::Value = serde_json::from_str(&stripped).unwrap();
        assert_eq!(value["url"], "https://example.com//path");
        assert_eq!(value["note"], "里边的 // 不是注释 /* 也不是 */");
        assert_eq!(value["on"], true);
    }

    #[test]
    fn json_comments_leave_plain_text_untouched() {
        let text = r#"{"a": [1, 2], "b": "x\"y // z"}"#;
        assert_eq!(strip_json_comments(text), text);
    }
}
