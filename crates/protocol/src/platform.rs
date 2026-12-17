//! Actions, widget data and secrets payloads (`docs/PROTOCOL.md` sections 9-11).

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `POST /api/action` body.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ActionRequest {
    pub page: String,
    pub widget: String,
    pub action: String,
    pub args: Value,
}

/// `POST /api/action` response.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ActionResponse {
    pub ok: bool,
    pub data: Option<Value>,
    pub error: Option<String>,
}

/// SSE `widget_data` payload.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WidgetDataEvent {
    pub page: String,
    pub widget: String,
    pub rev: u64,
    pub data: Value,
}

/// `GET /api/secrets` response (names only).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SecretsList {
    pub keys: Vec<String>,
}

/// `PUT /api/secrets` body; `value: null` deletes.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SecretPut {
    pub name: String,
    pub value: Option<String>,
}

impl fmt::Debug for SecretPut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecretPut")
            .field("name", &self.name)
            .field("value", &self.value.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rt<T: Serialize + for<'a> Deserialize<'a> + PartialEq + fmt::Debug>(v: T) {
        let j = serde_json::to_string(&v).unwrap();
        assert_eq!(serde_json::from_str::<T>(&j).unwrap(), v);
    }

    #[test]
    fn round_trips() {
        rt(ActionRequest {
            page: "home".into(),
            widget: "w3".into(),
            action: "demo.bump".into(),
            args: json!({"by": 1}),
        });
        rt(ActionResponse {
            ok: true,
            data: Some(json!(3)),
            error: None,
        });
        rt(ActionResponse {
            ok: false,
            data: None,
            error: Some("no".into()),
        });
        rt(WidgetDataEvent {
            page: "p".into(),
            widget: "w".into(),
            rev: 1,
            data: json!({"a": [1]}),
        });
        rt(SecretsList {
            keys: vec!["a".into(), "b".into()],
        });
        rt(SecretPut {
            name: "a".into(),
            value: Some("v".into()),
        });
        rt(SecretPut {
            name: "a".into(),
            value: None,
        });
    }

    #[test]
    fn defaults_and_wire() {
        let r: ActionRequest =
            serde_json::from_str(r#"{"page":"p","widget":"w","action":"a"}"#).unwrap();
        assert_eq!(r.args, Value::Null);
        let p: SecretPut = serde_json::from_str(r#"{"name":"a","value":null}"#).unwrap();
        assert_eq!(p.value, None);
    }

    #[test]
    fn secret_debug_is_redacted() {
        let p = SecretPut {
            name: "tok".into(),
            value: Some("hunter2".into()),
        };
        let d = format!("{p:?}");
        assert!(d.contains("tok") && !d.contains("hunter2"));
    }
}
