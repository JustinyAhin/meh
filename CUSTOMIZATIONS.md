# meh Justin

Use [`justin`](https://github.com/JustinyAhin/meh/tree/justin) for the customized edition. Start work from `origin/justin` and bring tested changes back there. The fork's default branch is still `main`. The versioned branches record earlier builds.

The first baseline is [upstream v0.4.0](https://github.com/dcramer/meh/releases/tag/v0.4.0) plus [the fork changes through 96e9bf7e0](https://github.com/JustinyAhin/meh/compare/89d9d017821db5072d2b465ea4648b15324ef04f...96e9bf7e0fcc28de7e7bc8016e1949519053a1f3). The baseline includes Mac, iOS and Android source. Android still needs a build and device check.

## Chats order

Keep Chats as a separate sidebar section. Sort ordinary chats newest first by the latest message sent by a person from a device. A new chat starts at its creation time. A send on another paired device counts when its history reaches the client.

The [send cache](crates/meh-client/src/copies/sends.rs) tracks user messages with a device and no thread sender. The [sidebar](crates/meh-client/src/sidebar.rs) uses this time for the customized view. General activity time would move rows during agent steps, plans, replies and subthread updates.

**Check** Send in A, then B. Open A and let its agent and subthreads finish. B should stay above A. Send in A and confirm it moves above B. Reopen the app and reconnect. Older history arriving late must not undo the latest send. Check that pinned chats and project threads stay in their own sections.

## Local chat groups

On Mac, Command-click individual chats or Shift-click a range, then drag the selection onto the main chat. On a phone, long press a chat, choose **Group chats**, select the chats, tap **Next** and choose the main chat. The main chat remains clickable. Use its chevron to collapse or expand, and the context menu to ungroup.

Groups are flat and local to the device. They organize existing chats without changing history, permissions, agent context or actual subthread relationships. The newest user send in any eligible member sets the position of the group. The main chat stays first and the children keep their order. A selected child can remain visible while collapsed.

**Check** Group B and C under A. Send in C and verify the group rises together. Collapse and restart. Check the fold state, keyboard navigation and the visible selection. Pin or archive a member and confirm it disappears from the group without duplicate rows. Ungroup and confirm each chat is still accessible. Reject cycles and nested groups. See [group rules](crates/meh-client/src/sidebar/chat_groups.rs), [Mac selection](crates/meh-app/src/sidebar/selection.rs) and [phone tests](crates/meh-phone/src/phone/tests.rs).

## Send now

On Mac, press **Control + Return** while the agent is busy to request immediate delivery. Ordinary Return still queues and Command + Return inserts a newline. On a phone, use **Send now** beside the busy composer. The normal arrow still queues.

Follow the existing interrupt behavior. Track the new message ID even when earlier messages are pending. Keep the queue in order and preserve running commands when the agent supports it. Never bypass attachment checks or turn a pending send into an answer to a newly arrived question.

**Check** Try an idle chat, a busy chat with one earlier queued message, an attachment still loading, and a question arriving during a send. On Mac, focus the empty composer and press **Control + Return** twice quickly. With eligible messages queued, expect one **Send all now** action that keeps running commands when supported. With nothing queued, expect no action. Confirm no lost or duplicated messages. See [Mac composer](crates/meh-app/src/composer.rs), [shared send logic](crates/meh-client/src/board.rs), [phone actions](crates/meh-phone/src/phone.rs), [iOS tests](ios/UITests/ThreadTests.swift) and [Android composer](android/app/src/main/java/tools/meh/phone/Composer.kt).

## App identity and builds

Keep the teal and mint [Mac icon](crates/meh-app/icons/meh.icns) and [iPhone icons](ios/Meh/Assets.xcassets/AppIcon.appiconset). Check default, dark and tinted appearances after any asset regeneration.

These are local packaging choices. A stock build from this branch does not automatically reproduce them.

| Platform | What to preserve |
| --- | --- |
| Mac | One custom app named **meh Justin**, bundle ID `com.justinyahin.meh.groups`. Compile with release optimizations on the dev update channel. Keep the official app separate. Both Mac copies share a running instance, so quit one before launching the other. |
| iPhone | **meh Justin**, bundle ID `com.justinyahin.meh.phone` and extension suffix `.push`. Preserve the signing team and isolated keychain so updates retain pairing. The current local build has no APNs push notifications. It pairs separately from the official app. |

## Before bringing in an upstream release

1. Branch from the current `justin` tip and record the upstream release tag. Compare behavior even when Git reports a clean merge.
2. Check the sidebar and composer on each platform. Run the focused client and phone tests, including group order, reconnect, queued delivery and attachment handling. Run the iOS UI tests `testGroupChatsAndChooseMain` and `testSendNowFromBusyComposer`.
3. Repeat the checks above on optimized builds. Compare switching between short and long conversations. The initial fork uses release optimizations and does not include a separate backport of upstream's later long-thread paging work.
4. Check icons, signing, pairing and local groups before replacing an installed copy. Record any skipped checks and update this guide when behavior changes.
