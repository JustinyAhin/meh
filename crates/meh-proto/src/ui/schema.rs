use super::{
    Around, Html, PromptTarget, View,
    html_page::{MAX_PROMPT_CHARS, MAX_SOURCE_LEN},
};
use crate::schema::{also, written};
use serde_json::{Value, json};

const THREAD: &str = "^[0-7][0-9A-HJKMNP-TV-Z]{25}$";

pub fn schema() -> Value {
    let mut all = written::<View>("What an extension draws", |generator| {
        let _ = generator.subschema_for::<PromptTarget>();
        generator.subschema_for::<Around>()
    });
    let is_there =
        |field: &str, its: Value| json!({"required": [field], "properties": {field: its}});
    let both = json!({"allOf": [is_there("thread", json!({"type": "string"})),
        is_there("open", json!({"not": {"type": "null"}}))]});
    let no_ask = json!({"properties": {"ask": {"type": "null"}}});
    let button = json!({"$ref": "#/definitions/Button"});
    let action = json!({"type": "object", "additionalProperties": false, "required": ["does"],
        "properties": {"does": {"type": "string"}, "about": true}});
    let prompt = json!({"$ref": "#/definitions/PromptTarget"});
    let non_blank = json!({"minLength": 1, "pattern": "\\S"});
    for (at, more) in [
        ("Row", json!({"not": both})),
        (
            "Row/properties/buttons",
            json!({"items": {"allOf": [button, no_ask]}}),
        ),
        (
            "Button/properties",
            json!({"action": action, "link": {"type": "string"}, "prompt": prompt}),
        ),
        (
            "Button",
            json!({"oneOf": [{"required": ["action"]}, {"required": ["link"]}, {"required": ["prompt"]}]}),
        ),
        (
            "PromptTarget/properties/text",
            json!({"minLength": 1, "maxLength": MAX_PROMPT_CHARS, "pattern": "\\S"}),
        ),
        (
            "PromptTarget/properties/source",
            json!({
                "minLength": 1,
                "maxLength": MAX_SOURCE_LEN,
                "pattern": "^[^\u{0000}-\u{001f}\u{007f}-\u{009f}]*[^\\s\u{0000}-\u{001f}\u{007f}-\u{009f}][^\u{0000}-\u{001f}\u{007f}-\u{009f}]*$"
            }),
        ),
        ("Stat/properties/label", non_blank.clone()),
        ("Stat/properties/value", non_blank),
        (
            "ChartSeries/properties/values/items",
            json!({"minimum": 0.0}),
        ),
        ("GraphBox/properties/thread", json!({"pattern": THREAD})),
        (
            "GraphBox",
            json!({"anyOf": [is_there("thread", json!({"type": "string"})), {"required": ["title"]}]}),
        ),
        (
            "Html/properties/text",
            json!({"maxLength": Html::MAX_TEXT_CHARS}),
        ),
        (
            "Search/properties/open",
            json!({"type": ["object", "null"]}),
        ),
    ] {
        also(&mut all, &format!("/definitions/{at}"), more);
    }
    let definitions = all["definitions"].as_object_mut();
    for (name, its) in definitions.into_iter().flatten() {
        if its["type"] == "object" && !["Around", "Html"].contains(&&**name) {
            also(its, "", json!({"additionalProperties": false}));
        }
    }
    let kinds = all
        .pointer_mut("/definitions/View/oneOf")
        .and_then(Value::as_array_mut);
    for its in kinds.into_iter().flatten() {
        if its["properties"]["view"]["const"] == "column" {
            let nothing_around = json!({"properties": {"up": false, "trail": false, "search": false, "data": false}});
            let child = json!({"allOf": [{"$ref": "#/definitions/View"}, nothing_around]});
            also(its, "/properties/children", json!({"items": child}));
        }
        if its["properties"]["view"]["const"] == "table" {
            let wide = |many: u32| {
                let all = json!({"minItems": many, "maxItems": many});
                json!({"properties": {"head": all, "rows": {"items": all}}})
            };
            let widths = [2, 3, 4, 5].map(wide);
            also(its, "", json!({"anyOf": widths}));
        }
        if its["properties"]["view"]["const"] == "stats" {
            also(
                its,
                "/properties/stats",
                json!({"minItems": 1, "maxItems": 6}),
            );
        }
        if its["properties"]["view"]["const"] == "chart" {
            also(
                its,
                "/properties/labels",
                json!({"minItems": 2, "maxItems": 120}),
            );
            also(
                its,
                "/properties/series",
                json!({"minItems": 1, "maxItems": 4}),
            );
            also(its, "/properties/markers", json!({"maxItems": 12}));
        }
    }
    let parts = ["View", "Around"].map(|its| json!({"$ref": format!("#/definitions/{its}")}));
    also(&mut all, "", json!({"allOf": parts}));
    all
}
