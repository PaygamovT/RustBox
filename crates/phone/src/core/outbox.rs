//! Order of the actions a widget sends. Every action used to travel on its own connection, so while a
//! slider was dragged an older value could arrive after a newer one and win. Here the actions of one
//! control go one after another, and what a newer one makes pointless is never sent.

use std::collections::{HashMap, VecDeque};

use rustbox_protocol::ActionRequest;
use serde_json::Value;

/// Arguments that carry an absolute slider position.
const POSITIONS: &[&str] = &["level", "gain", "left", "right"];
const MAX_WAITING: usize = 64;

/// Waiting actions by lane; a lane exists while a worker is sending from it.
#[derive(Default)]
pub struct Outbox {
    lanes: HashMap<String, VecDeque<ActionRequest>>,
}

impl Outbox {
    /// Queue `req`. `Some(lane)` = nobody serves its lane yet: start a worker.
    pub fn push(&mut self, req: ActionRequest) -> Option<String> {
        let lane = format!("{}/{}/{}", req.page, req.widget, req.action);
        if let Some(q) = self.lanes.get_mut(&lane) {
            let merged = q.back_mut().is_some_and(|last| merge(last, &req));
            if !merged && q.len() < MAX_WAITING {
                q.push_back(req);
            }
            return None;
        }
        self.lanes.insert(lane.clone(), VecDeque::from([req]));
        Some(lane)
    }

    /// Next action of `lane`; `None` ends its worker.
    pub fn next(&mut self, lane: &str) -> Option<ActionRequest> {
        let next = self.lanes.get_mut(lane).and_then(VecDeque::pop_front);
        if next.is_none() {
            self.lanes.remove(lane);
        }
        next
    }
}

/// Fold `new` into `last`, which was not sent yet: a slider keeps only its newest position,
/// pointer movements add up. `false` = both have to be sent.
fn merge(last: &mut ActionRequest, new: &ActionRequest) -> bool {
    let (Some(old), Some(args)) = (last.args.as_object_mut(), new.args.as_object()) else {
        return false;
    };
    if new.action == "input.mouse" {
        let op = args.get("op").and_then(Value::as_str);
        if op != old.get("op").and_then(Value::as_str) || !matches!(op, Some("move" | "scroll")) {
            return false;
        }
        for k in ["dx", "dy"] {
            if let Some(d) = args.get(k).and_then(Value::as_f64) {
                let sum = old.get(k).and_then(Value::as_f64).unwrap_or(0.0) + d;
                old.insert(k.into(), sum.into());
            }
        }
        return true;
    }
    let same_control = old.len() == args.len()
        && args
            .iter()
            .all(|(k, v)| POSITIONS.contains(&k.as_str()) || old.get(k) == Some(v))
        && args.keys().any(|k| POSITIONS.contains(&k.as_str()));
    if same_control {
        *old = args.clone();
    }
    same_control
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn act(action: &str, args: Value) -> ActionRequest {
        ActionRequest {
            page: "p".into(),
            widget: "w".into(),
            action: action.into(),
            args,
        }
    }

    #[test]
    fn a_slider_sends_only_its_newest_position() {
        let mut o = Outbox::default();
        let lane = o.push(act("audio.volume", json!({ "level": 10 }))).unwrap();
        assert_eq!(o.next(&lane).unwrap().args["level"], 10);
        // the first one is on its way while the finger goes on
        for l in [20, 60, 100] {
            assert!(o.push(act("audio.volume", json!({ "level": l }))).is_none());
        }
        assert_eq!(o.next(&lane).unwrap().args["level"], 100);
        assert!(o.next(&lane).is_none());
        assert!(
            o.push(act("audio.volume", json!({ "level": 5 }))).is_some(),
            "a new worker is needed"
        );
    }

    #[test]
    fn different_targets_and_plain_buttons_are_all_sent() {
        let mut o = Outbox::default();
        let lane = o
            .push(act("audio.app.volume", json!({ "app": "a", "level": 1 })))
            .unwrap();
        o.push(act("audio.app.volume", json!({ "app": "b", "level": 2 })));
        o.push(act("audio.app.volume", json!({ "app": "b", "level": 3 })));
        assert_eq!(o.next(&lane).unwrap().args["app"], "a");
        assert_eq!(
            o.next(&lane).unwrap().args,
            json!({ "app": "b", "level": 3 })
        );
        assert!(o.next(&lane).is_none());
        let lane = o.push(act("counter.add", json!({ "n": 1 }))).unwrap();
        o.push(act("counter.add", json!({ "n": 1 })));
        assert!(
            o.next(&lane).is_some() && o.next(&lane).is_some(),
            "two taps count twice"
        );
    }

    #[test]
    fn pointer_moves_add_up_and_clicks_stay_in_order() {
        let mut o = Outbox::default();
        let lane = o
            .push(act(
                "input.mouse",
                json!({ "op": "move", "dx": 1.0, "dy": 2.0 }),
            ))
            .unwrap();
        o.push(act(
            "input.mouse",
            json!({ "op": "move", "dx": 3.0, "dy": -1.0 }),
        ));
        o.push(act(
            "input.mouse",
            json!({ "op": "click", "button": "left" }),
        ));
        o.push(act(
            "input.mouse",
            json!({ "op": "click", "button": "left" }),
        ));
        assert_eq!(
            o.next(&lane).unwrap().args,
            json!({ "op": "move", "dx": 4.0, "dy": 1.0 })
        );
        assert_eq!(o.next(&lane).unwrap().args["op"], "click");
        assert_eq!(o.next(&lane).unwrap().args["op"], "click");
    }
}
