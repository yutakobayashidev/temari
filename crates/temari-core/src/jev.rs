//! Jev, a typed-decision model, as the classifier (ADR 0006).
//!
//! The question wording matches the name-only experiment and, for Items with
//! an excerpt, the Content Reading experiment. Their recorded responses set
//! the default thresholds; change the wording and the thresholds together.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use crate::classify::{Classifier, ItemFacts, Judgement};
use crate::structure::Destination;

pub struct Jev {
    key: String,
    model: String,
    base_url: String,
    agent: ureq::Agent,
}

impl Jev {
    pub fn new(key: String) -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(60)))
            .build()
            .into();
        Self {
            key,
            model: "jev-latest".into(),
            base_url: "https://api.typesafe.ai".into(),
            agent,
        }
    }

    /// Reads the key from `TYPESAFEAI_API_KEY`, or from the file named by
    /// `TEMARI_JEV_KEY_FILE`.
    pub fn from_env() -> Result<Self> {
        if let Ok(k) = std::env::var("TYPESAFEAI_API_KEY") {
            return Ok(Self::new(k.trim().to_string()));
        }
        if let Some(path) = std::env::var_os("TEMARI_JEV_KEY_FILE") {
            let k = std::fs::read_to_string(&path)
                .with_context(|| format!("reading {}", path.to_string_lossy()))?;
            return Ok(Self::new(k.trim().to_string()));
        }
        bail!("set TYPESAFEAI_API_KEY or TEMARI_JEV_KEY_FILE to use Jev")
    }

    fn ask(&self, item: &ItemFacts, destinations: &[Destination]) -> Result<Judgement> {
        let criteria: serde_json::Map<String, Value> = destinations
            .iter()
            .map(|d| (d.name.clone(), Value::String(d.description.clone())))
            .collect();
        let listing = destinations
            .iter()
            .map(|d| d.description.as_str())
            .collect::<Vec<_>>()
            .join("; ");
        let body = request(&self.model, item, &criteria, &listing).to_string();
        let mut last = None;
        for attempt in 0..4u32 {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(500 << attempt));
            }
            let res = self
                .agent
                .post(format!("{}/v1/systemone", self.base_url))
                .header("authorization", &format!("Bearer {}", self.key))
                .header("content-type", "application/json")
                .send(body.as_bytes());
            match res {
                Ok(mut r) => return parse(&r.body_mut().read_to_string()?),
                Err(ureq::Error::StatusCode(code)) if code < 500 && code != 429 => {
                    bail!("Jev rejected the request with HTTP {code}")
                }
                Err(e) => last = Some(e),
            }
        }
        Err(last
            .map(anyhow::Error::from)
            .unwrap_or_else(|| anyhow::anyhow!("Jev request failed")))
    }
}

/// Builds the request for one Item. An Item with an excerpt is asked with the
/// wording of the Content Reading experiment, which adds the excerpt to the
/// state and lets both questions use it (ADR 0010).
fn request(
    model: &str,
    item: &ItemFacts,
    criteria: &serde_json::Map<String, Value>,
    listing: &str,
) -> Value {
    let mut state = json!({
        "context": "利用者が整理を任せたフォルダにあるファイル",
        "file_name": item.name,
        "extension": item.extension,
        "size_bytes": item.size,
        "modified": item.modified,
    });
    let (dest, scope, fits, no_clue) = match &item.excerpt {
        None => (
            "このファイルを置くべき分類先はどれか。ファイルの情報だけから判断する。".to_string(),
            format!(
                "このファイルを置く分類先を、ファイルの名前・拡張子・サイズから1つに決められる。分類先: {listing}"
            ),
            "名前や拡張子から、どれか1つの分類先にはっきり当てはまる",
            "どの分類先かを決める手がかりが、名前・拡張子・サイズのどれにもない",
        ),
        Some(excerpt) => {
            state["content_excerpt"] = Value::String(excerpt.clone());
            (
                "このファイルを置くべき分類先はどれか。ファイルの情報と中身の抜粋から判断する。"
                    .to_string(),
                format!(
                    "このファイルを置く分類先を、ファイルの名前・拡張子・サイズと中身の抜粋から1つに決められる。分類先: {listing}"
                ),
                "名前や中身の抜粋から、どれか1つの分類先にはっきり当てはまる",
                "どの分類先かを決める手がかりが、名前にも中身の抜粋にもない",
            )
        }
    };
    json!({
        "model": model,
        "state": state,
        "questions": {
            "dest": {
                "type": "choice",
                "instructions": dest,
                "criteria": criteria,
            },
            "in_scope": {
                "type": "noul",
                "instructions": scope,
                "criteria": {
                    "true": fits,
                    "false": no_clue,
                },
            },
        },
    })
}

fn parse(text: &str) -> Result<Judgement> {
    let v: Value = serde_json::from_str(text)?;
    let a = &v["answers"];
    Ok(Judgement {
        choice: a["dest"]["choice"]
            .as_str()
            .context("missing choice")?
            .to_string(),
        confidence: a["dest"]["confidence"]
            .as_f64()
            .context("missing confidence")?,
        scope: a["in_scope"]["noul"].as_f64().context("missing scope")?,
    })
}

impl Classifier for Jev {
    fn judge(&self, items: &[ItemFacts], destinations: &[Destination]) -> Result<Vec<Judgement>> {
        items.iter().map(|i| self.ask(i, destinations)).collect()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Map, Value};

    use crate::classify::ItemFacts;

    fn facts(excerpt: Option<&str>) -> ItemFacts {
        ItemFacts {
            name: "scan.pdf".into(),
            extension: "pdf".into(),
            size: 10,
            modified: "2026-11-30".into(),
            excerpt: excerpt.map(str::to_string),
        }
    }

    #[test]
    fn name_only_requests_carry_no_excerpt() {
        let r = super::request("m", &facts(None), &Map::new(), "書類");
        assert!(r["state"].get("content_excerpt").is_none());
        let scope = r["questions"]["in_scope"]["instructions"].as_str().unwrap();
        assert!(!scope.contains("中身"));
    }

    #[test]
    fn excerpts_go_into_the_state_and_the_wording() {
        let r = super::request("m", &facts(Some("請求書 2026年11月")), &Map::new(), "書類");
        assert_eq!(
            r["state"]["content_excerpt"],
            Value::from("請求書 2026年11月")
        );
        assert_eq!(
            r["questions"]["dest"]["instructions"],
            Value::from(
                "このファイルを置くべき分類先はどれか。ファイルの情報と中身の抜粋から判断する。"
            )
        );
        assert_eq!(
            r["questions"]["in_scope"]["instructions"],
            Value::from(
                "このファイルを置く分類先を、ファイルの名前・拡張子・サイズと中身の抜粋から1つに決められる。分類先: 書類"
            )
        );
        assert_eq!(
            r["questions"]["in_scope"]["criteria"]["false"],
            Value::from("どの分類先かを決める手がかりが、名前にも中身の抜粋にもない")
        );
    }

    #[test]
    fn parses_responses() {
        let j = super::parse(r#"{"model":"jev-1.14.0","answers":{"dest":{"type":"choice","choice":"写真","confidence":0.97,"probabilities":{}},"in_scope":{"type":"noul","noul":0.8}}}"#).unwrap();
        assert_eq!(j.choice, "写真");
        assert!((j.scope - 0.8).abs() < 1e-9);
    }
}
