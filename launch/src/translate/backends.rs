//! Translation services behind one interface. Each request is a blocking HTTP call made
//! from the provider's worker thread.

use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Clone, PartialEq)]
pub struct Translation {
    pub text: String,
    /// Detected source language code, when the service says.
    pub source: Option<String>,
    /// Other renderings (dictionary terms), best first.
    pub alternatives: Vec<String>,
}

pub trait Translator: Send + Sync {
    fn name(&self) -> &'static str;
    /// `to` is an ISO 639-1 code; a missing source is detected by the service.
    fn translate(
        &self,
        agent: &crate::http::Agent,
        text: &str,
        source: Option<&str>,
        to: &str,
    ) -> Result<Translation, String>;
    fn checked(&self, agent: &crate::http::Agent, text: &str, source: Option<&str>, to: &str,
        active: &dyn Fn() -> bool) -> Result<Translation, String> {
        if !active() { return Err("cancelled".into()); }
        self.translate(agent, text, source, to)
    }
    /// A page with this translation, for opening in the browser.
    fn web_url(&self, text: &str, to: &str) -> Option<String> {
        let _ = (text, to);
        None
    }
}

pub fn agent(timeout: Duration) -> crate::http::Agent {
    crate::http::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(true)
        .build()
        .new_agent()
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Google's keyless endpoint used by browser extensions (`client=gtx`). Unofficial: it
/// may start answering 429.
pub struct Google;

impl Translator for Google {
    fn name(&self) -> &'static str {
        "Google"
    }

    fn translate(
        &self,
        agent: &crate::http::Agent,
        text: &str,
        source: Option<&str>,
        to: &str,
    ) -> Result<Translation, String> {
        #[derive(Deserialize)]
        struct Sentence {
            trans: Option<String>,
        }
        #[derive(Deserialize)]
        struct Dict {
            terms: Vec<String>,
        }
        #[derive(Deserialize)]
        struct Reply {
            sentences: Vec<Sentence>,
            src: Option<String>,
            dict: Option<Vec<Dict>>,
        }
        let r: Reply = agent
            .get("https://translate.googleapis.com/translate_a/single")
            .query("client", "gtx")
            .query("sl", source.unwrap_or("auto"))
            .query("tl", to)
            .query("dt", "t")
            .query("dt", "bd")
            .query("dj", "1")
            .query("q", text)
            .call()
            .map_err(err)?
            .body_mut()
            .read_json()
            .map_err(err)?;
        let text_out: String = r
            .sentences
            .iter()
            .filter_map(|s| s.trans.as_deref())
            .collect();
        if text_out.is_empty() {
            return Err("empty answer".into());
        }
        let alternatives = r
            .dict
            .unwrap_or_default()
            .into_iter()
            .flat_map(|d| d.terms)
            .filter(|t| *t != text_out)
            .collect();
        Ok(Translation {
            text: text_out,
            source: r.src,
            alternatives,
        })
    }

    fn web_url(&self, text: &str, to: &str) -> Option<String> {
        Some(format!(
            "https://translate.google.com/?sl=auto&tl={to}&text={}&op=translate",
            percent_encode(text)
        ))
    }
}

pub struct DeepL {
    pub key: String,
}

impl Translator for DeepL {
    fn name(&self) -> &'static str {
        "DeepL"
    }

    fn translate(
        &self,
        agent: &crate::http::Agent,
        text: &str,
        source: Option<&str>,
        to: &str,
    ) -> Result<Translation, String> {
        // Free keys end in ":fx" and have their own host.
        let host = if self.key.ends_with(":fx") {
            "api-free.deepl.com"
        } else {
            "api.deepl.com"
        };
        let target = match to {
            "en" => "EN-US".to_owned(),
            "pt" => "PT-PT".to_owned(),
            other => other.to_ascii_uppercase(),
        };
        let mut body = json!({ "text": [text], "target_lang": target });
        if let Some(code) = source {
            body["source_lang"] = json!(code.to_ascii_uppercase());
        }
        let v: Value = agent
            .post(&format!("https://{host}/v2/translate"))
            .header("Authorization", &format!("DeepL-Auth-Key {}", self.key))
            .send_json(body)
            .map_err(err)?
            .body_mut()
            .read_json()
            .map_err(err)?;
        let t = &v["translations"][0];
        Ok(Translation {
            text: t["text"]
                .as_str()
                .ok_or("no text in the answer")?
                .to_owned(),
            source: t["detected_source_language"]
                .as_str()
                .map(str::to_lowercase),
            alternatives: Vec::new(),
        })
    }

    fn web_url(&self, text: &str, to: &str) -> Option<String> {
        Some(format!(
            "https://www.deepl.com/translator#auto/{to}/{}",
            percent_encode(text)
        ))
    }
}

pub struct LibreTranslate {
    pub url: String,
    pub key: Option<String>,
}

impl Translator for LibreTranslate {
    fn name(&self) -> &'static str {
        "LibreTranslate"
    }

    fn translate(
        &self,
        agent: &crate::http::Agent,
        text: &str,
        source: Option<&str>,
        to: &str,
    ) -> Result<Translation, String> {
        let mut body = json!({ "q": text, "source": source.unwrap_or("auto"), "target": to, "format": "text", "alternatives": 3 });
        if let Some(k) = &self.key {
            body["api_key"] = json!(k);
        }
        let v: Value = agent
            .post(&format!("{}/translate", self.url.trim_end_matches('/')))
            .send_json(body)
            .map_err(err)?
            .body_mut()
            .read_json()
            .map_err(err)?;
        Ok(Translation {
            text: v["translatedText"]
                .as_str()
                .ok_or("no translatedText in the answer")?
                .to_owned(),
            source: v["detectedLanguage"]["language"]
                .as_str()
                .map(str::to_owned),
            alternatives: v["alternatives"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
        })
    }
}

/// A Lingva instance: an alternative front end to Google, no key.
pub struct Lingva {
    pub url: String,
}

impl Translator for Lingva {
    fn name(&self) -> &'static str {
        "Lingva"
    }

    fn translate(
        &self,
        agent: &crate::http::Agent,
        text: &str,
        source: Option<&str>,
        to: &str,
    ) -> Result<Translation, String> {
        let url = format!(
            "{}/api/v1/{}/{to}/{}",
            self.url.trim_end_matches('/'),
            source.unwrap_or("auto"),
            percent_encode(text)
        );
        let v: Value = agent
            .get(&url)
            .call()
            .map_err(err)?
            .body_mut()
            .read_json()
            .map_err(err)?;
        let alternatives = v["info"]["extraTranslations"]
            .as_array()
            .map(|groups| {
                groups
                    .iter()
                    .flat_map(|g| g["list"].as_array().into_iter().flatten())
                    .filter_map(|x| x["word"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        Ok(Translation {
            text: v["translation"]
                .as_str()
                .ok_or("no translation in the answer")?
                .to_owned(),
            source: v["info"]["detectedSource"].as_str().map(str::to_owned),
            alternatives,
        })
    }

    fn web_url(&self, text: &str, to: &str) -> Option<String> {
        Some(format!(
            "{}/auto/{to}/{}",
            self.url.trim_end_matches('/'),
            percent_encode(text)
        ))
    }
}

pub struct Yandex {
    pub key: String,
    pub folder_id: String,
}

impl Translator for Yandex {
    fn name(&self) -> &'static str {
        "Яндекс"
    }

    fn translate(
        &self,
        agent: &crate::http::Agent,
        text: &str,
        source: Option<&str>,
        to: &str,
    ) -> Result<Translation, String> {
        let mut body =
            json!({ "folderId": self.folder_id, "texts": [text], "targetLanguageCode": to });
        if let Some(code) = source {
            body["sourceLanguageCode"] = json!(code);
        }
        let v: Value = agent
            .post("https://translate.api.cloud.yandex.net/translate/v2/translate")
            .header("Authorization", &format!("Api-Key {}", self.key))
            .send_json(body)
            .map_err(err)?
            .body_mut()
            .read_json()
            .map_err(err)?;
        let t = &v["translations"][0];
        Ok(Translation {
            text: t["text"]
                .as_str()
                .ok_or("no text in the answer")?
                .to_owned(),
            source: t["detectedLanguageCode"].as_str().map(str::to_owned),
            alternatives: Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoding() {
        assert_eq!(
            percent_encode("рычаг a/b"),
            "%D1%80%D1%8B%D1%87%D0%B0%D0%B3%20a%2Fb"
        );
    }

    /// Inspect the exact requests without contacting the public services or modifying process-wide PATH.
    #[test]
    fn source_field_for_every_provider() {
        use std::{fs, os::unix::fs::PermissionsExt, process::Command};
        const ENV: &str = "HIKARI_TEST_TRANSLATE_CURL_CONFIG";
        let Ok(path) = std::env::var(ENV) else {
            let dir = tempfile::tempdir().unwrap();
            let script = dir.path().join("curl");
            fs::write(&script, r#"#!/bin/sh
/bin/cat > "$HIKARI_TEST_TRANSLATE_CURL_CONFIG"
printf '%s' '{"sentences":[{"trans":"ok"}],"src":"en","translations":[{"text":"ok"}],"translatedText":"ok","translation":"ok"}'
"#).unwrap();
            fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
            let output = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "translate::backends::tests::source_field_for_every_provider",
                ])
                .env("PATH", dir.path())
                .env(ENV, dir.path().join("request"))
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stdout)
            );
            return;
        };
        let agent = agent(Duration::from_secs(2));
        let providers: [(Box<dyn Translator>, &str, &str, &str); 5] = [
            (Box::new(Google), "sl=en", "sl=auto", "tl=lv"),
            (
                Box::new(DeepL { key: "fake".into() }),
                "source_lang",
                "source_lang",
                "target_lang",
            ),
            (
                Box::new(Yandex {
                    key: "fake".into(),
                    folder_id: "fixture".into(),
                }),
                "sourceLanguageCode",
                "sourceLanguageCode",
                "targetLanguageCode",
            ),
            (
                Box::new(Lingva {
                    url: "http://example.invalid".into(),
                }),
                "/en/lv/",
                "/auto/lv/",
                "/lv/",
            ),
            (
                Box::new(LibreTranslate {
                    url: "http://example.invalid".into(),
                    key: None,
                }),
                r#""source":"en""#,
                r#""source":"auto""#,
                r#""target":"lv""#,
            ),
        ];
        for (b, explicit, auto, target) in providers {
            for source in [None, Some("en")] {
                assert_eq!(
                    b.translate(&agent, "synthetic", source, "lv").unwrap().text,
                    "ok"
                );
                let request = fs::read_to_string(&path).unwrap().replace(r#"\""#, r#"""#);
                assert!(request.contains(target), "{}", b.name());
                match b.name() {
                    "DeepL" | "Яндекс" => {
                        let expect = if b.name() == "DeepL" { "EN" } else { "en" };
                        assert_eq!(
                            request.contains(&format!(r#""{explicit}":"{expect}""#)),
                            source.is_some()
                        );
                        if source.is_none() {
                            assert!(!request.contains(auto));
                        }
                    }
                    _ => assert!(
                        request.contains(if source.is_some() { explicit } else { auto }),
                        "{}",
                        b.name()
                    ),
                }
            }
        }
    }

    /// Hits Google: `cargo test -p dart-translate -- --ignored live_google --nocapture`.
    #[test]
    #[ignore]
    fn live_google() {
        let t = Google
            .translate(&agent(Duration::from_secs(5)), "рычаг", None, "lv")
            .unwrap();
        println!("{t:?}");
        assert_eq!(t.source.as_deref(), Some("ru"));
        assert!(!t.text.is_empty());
    }
}
