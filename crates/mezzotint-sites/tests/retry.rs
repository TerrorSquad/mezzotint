//! The retry policy's changes to a job ("Retry", and a /mini/ address is never asked for).

use mezzotint_sites::retry::*;
use serde_json::{Value, json};

fn picture(src: &str, file: &str, pixels: u64) -> Value {
    json!({ "status": "saved", "src": src, "file": file, "width": pixels, "height": 1 })
}

fn job(items: Vec<Value>) -> Value {
    json!({ "id": "j", "status": "done", "complete": true, "retryAt": "2026-01-01T00:00:00.000Z", "items": items })
}

#[test]
fn retry_waiting_clears_retry_at() {
    let mut j = job(vec![json!({ "status": "waiting" })]);
    assert!(retry_waiting(&mut j));
    assert_eq!((&j["complete"], &j["retryAt"]), (&json!(false), &Value::Null));
    // nothing waiting: the job is left alone
    let mut j = job(vec![picture("https://a.com/full/1.jpg", "a.jpg", 1000)]);
    assert!(!retry_waiting(&mut j));
    assert_eq!(
        (&j["complete"], &j["retryAt"]),
        (&json!(true), &json!("2026-01-01T00:00:00.000Z"))
    );
}

#[test]
fn upgrade_marks_thumbs_waiting() {
    let mut j = job(vec![
        picture("https://a.com/full/1.jpg", "a.jpg", 1000),
        picture("https://a.com/full/2.jpg", "b.jpg", 1000),
        picture("https://a.com/mini/3.jpg", "c.jpg", 100), // small copy, under a quarter of the typical pixels
        picture("https://a.com/mini/4.jpg", "d.jpg", 900), // small address, but the pixels say it is the full picture
        json!({ "status": "saved", "src": "https://a.com/t/5.jpg", "thumb": "https://a.com/t/5.jpg", "file": "e.jpg" }),
    ]);
    assert_eq!(thumb_only(&j).len(), 2);
    assert_eq!(upgrade_thumbs(&mut j), 2);
    for (n, replaces) in [(2, "c.jpg"), (4, "e.jpg")] {
        assert_eq!(
            (&j["items"][n]["status"], &j["items"][n]["replaces"]),
            (&json!("waiting"), &json!(replaces))
        );
    }
    assert_eq!(j["items"][3]["status"], "saved");
    assert_eq!((&j["complete"], &j["retryAt"]), (&json!(false), &Value::Null));
    // nothing left to upgrade now
    assert_eq!(upgrade_thumbs(&mut j), 0);
}

#[test]
fn what_is_worth_another_try() {
    assert!(fixable_item(&json!({ "status": "failed", "reason": "timeout" })));
    assert!(fixable_item(&json!({ "status": "failed" })));
    assert!(!fixable_item(&json!({ "status": "failed", "reason": "not-found" })));
    assert!(!fixable_item(&json!({ "status": "saved" })));
    assert!(unfinished_job(&job(vec![json!({ "status": "waiting" })])));
    assert!(!unfinished_job(&job(vec![
        json!({ "status": "failed", "reason": "not-found" })
    ])));
    let mut stopped = job(vec![json!({ "status": "waiting" })]);
    stopped["status"] = json!("stopped");
    assert!(!unfinished_job(&stopped));
    stopped["status"] = json!("failed");
    stopped["reason"] = json!("disk-full");
    assert!(!unfinished_job(&stopped));
}
