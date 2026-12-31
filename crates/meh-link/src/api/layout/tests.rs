use super::*;
use crate::api::{Index, News, chat_groups::Membership};
use serde_json::json;

#[test]
fn imports_respect_explicit_unfolds_and_the_first_order() {
    let [a, b, gone] = [1, 2, 3].map(ProjectId::made_at);
    let [phone, desktop] = [1, 2].map(DeviceId::made_at);
    let thread = ThreadId::made_at(1);
    let mut layout = Layout::default();
    let mut apply = |replica, sequence, edit| {
        assert!(layout.apply(
            &EditLayout {
                replica,
                operation: None,
                sequence,
                edit
            },
            [a, b].into_iter()
        ));
    };
    apply(
        phone,
        1,
        Edit::Fold {
            target: Target::Thread(thread),
            folded: false,
        },
    );
    apply(
        phone,
        2,
        Edit::Import {
            order: vec![],
            folded: vec![Target::Chats],
        },
    );
    apply(
        desktop,
        1,
        Edit::Import {
            order: vec![b, gone, b, a],
            folded: vec![Target::Thread(thread), Target::Project(a)],
        },
    );
    apply(
        phone,
        3,
        Edit::Fold {
            target: Target::Chats,
            folded: false,
        },
    );
    apply(
        desktop,
        2,
        Edit::Import {
            order: vec![a, b],
            folded: vec![Target::Chats, Target::Group(thread)],
        },
    );
    assert_eq!(layout.order, [b, a]);
    assert!(!layout.folded(Target::Chats));
    assert!(!layout.folded(Target::Thread(thread)));
    assert!(layout.folded(Target::Project(a)));
    assert!(layout.folded(Target::Group(thread)));
    assert_eq!(
        (layout.revision, layout.ack(phone), layout.ack(desktop)),
        (5, 3, 2)
    );
}

#[test]
fn moves_use_the_latest_order_and_consume_missing_anchors() {
    let [a, b, c, d] = [1, 2, 3, 4].map(ProjectId::made_at);
    let mut layout = Layout::default();
    let replica = DeviceId::made_at(1);
    let mut check =
        |sequence, source, target, after, projects: &[ProjectId], expected: &[ProjectId]| {
            let edit = Edit::Move {
                source,
                target,
                after,
            };
            assert!(layout.apply(
                &EditLayout {
                    replica,
                    operation: None,
                    sequence,
                    edit
                },
                projects.iter().copied()
            ));
            assert_eq!(layout.order, expected);
            assert_eq!(layout.ack(replica), sequence);
        };
    check(1, c, a, false, &[a, b, c], &[c, a, b]);
    check(2, c, b, true, &[a, b, c, d], &[a, b, c, d]);
    check(3, d, b, false, &[a, c, d], &[a, b, c, d]);
    check(4, b, c, true, &[a, c, d], &[a, b, c, d]);
    check(5, d, c, false, &[a, c, d], &[a, d, c]);
}

#[test]
fn layout_news_keeps_the_existing_tag_and_tolerates_unknown_layouts() {
    #[derive(Deserialize)]
    #[serde(tag = "news", rename_all = "snake_case")]
    enum Older {
        ChatGroups { membership: Membership },
        NotificationsSeen { at_ms: u64 },
    }
    let membership = Membership::default();
    let mut index = Index::default();
    let mut wire = json!(News::ChatGroups {
        membership: membership.clone(),
        layout: Some(Layout::default())
    });
    let ordinary = json!(News::NotificationsSeen { at_ms: 42 });
    let stream: Vec<Older> = serde_json::from_value(json!([wire, ordinary])).unwrap();
    assert!(
        matches!(&stream[..], [Older::ChatGroups { membership: current }, Older::NotificationsSeen { at_ms: 42 }] if current == &membership)
    );
    index.apply(serde_json::from_value(wire.clone()).unwrap());
    assert_eq!(index.layout, Some(Layout::default()));
    wire["layout"]["folded"] = json!(["future"]);
    wire["membership"]["revision"] = json!(3);
    index.apply(serde_json::from_value(wire).unwrap());
    assert_eq!(index.layout, Some(Layout::default()));
    assert_eq!(index.chat_groups.unwrap().revision, 3);
}

#[test]
fn layout_receipts_survive_restart_and_legacy_requests_replace_them() {
    let replica = DeviceId::made_at(1);
    let operation = EditId::made_at(1);
    let mut layout = Layout::default();
    let mut asked = EditLayout {
        replica,
        sequence: 1,
        operation: Some(operation),
        edit: Edit::Fold {
            target: Target::Chats,
            folded: true,
        },
    };
    assert!(layout.apply(&asked, std::iter::empty()));
    let mut wire = json!(layout);
    let mut restored: Layout = serde_json::from_value(wire.clone()).unwrap();
    assert!(restored.matches_receipt(replica, Some(operation)));
    assert!(!restored.matches_receipt(replica, Some(EditId::made_at(2))));

    wire.as_object_mut().unwrap().remove("receipts");
    let older: Layout = serde_json::from_value(wire).unwrap();
    assert_eq!(older.ack(replica), 1);
    assert!(older.matches_receipt(replica, Some(operation)));

    asked.sequence = 2;
    let mut wire = json!(asked);
    wire.as_object_mut().unwrap().remove("operation");
    let legacy = serde_json::from_value(wire).unwrap();
    assert!(restored.apply(&legacy, std::iter::empty()));
    assert!(!restored.matches_receipt(replica, Some(operation)));
    assert!(restored.matches_receipt(replica, None));
}
