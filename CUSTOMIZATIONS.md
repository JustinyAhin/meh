# meh Justin

Use [`justin`](https://github.com/JustinyAhin/meh/tree/justin) for the customized edition. Start work from `origin/justin` and bring tested changes back there. The fork's default branch is still `main`. The versioned branches record earlier builds.

The first baseline is [upstream v0.4.0](https://github.com/dcramer/meh/releases/tag/v0.4.0) plus [the fork changes through 96e9bf7e0](https://github.com/JustinyAhin/meh/compare/89d9d017821db5072d2b465ea4648b15324ef04f...96e9bf7e0fcc28de7e7bc8016e1949519053a1f3). The baseline includes Mac, iOS and Android source. Android still needs a build and device check.

## Organize the sidebar

On iPhone, iPad and Android, tap a project name to collapse its section. Tap again to expand it. The open thread stays visible. A dot on the header shows when a hidden thread needs your attention.

![On iPhone, collapsing acme-web keeps the open thread visible and moves the amber attention dot to the project header.](docs/customizations/iphone-project.png)

To move a project on a phone or tablet, press and hold its name. The sidebar shows just the project headers. Drag to another header and release at the line. The threads return in their new position with the same sections collapsed. With VoiceOver or TalkBack, use **Move up** or **Move down**.

![Holding calc on iPhone shows compact project headers. Dropping it below acme-web moves both calc threads and keeps acme-web collapsed.](docs/customizations/iphone-reorder.png)

Tap **Chats** to hide the whole list except for the open chat. To hide just the chats under one main chat, tap the chevron beside that chat. Expanding **Chats** preserves which groups you collapsed.

![On iPhone, Launch plan expands to show Release notes. Collapsing that group leaves Design review visible. Collapsing Chats leaves only the open chat, Launch plan.](docs/customizations/iphone-chats.png)

On desktop, drag a project header onto another project to move the entire section. The line shows where it will land. Click the header to collapse or expand it. Pinned threads stay at the top and Chats stays below the projects.

![On Mac, dragging acme-web above calc moves all three threads with it. The pinned thread stays at the top.](docs/customizations/desktop-reorder.png)

Update the gateway and each app to share project order and collapsed sections across paired devices. Collapsing or expanding a project, **Chats**, a chat group or a thread with subthreads changes it everywhere. Each device keeps its own open thread. Selecting chats temporarily reveals the list on that device.

The gateway keeps the first saved project order it receives and imports existing folds where no one has made a choice yet. With an older gateway or while offline, the app saves changes locally across restarts. When it reconnects to an updated gateway, changes take effect in the order the gateway receives them.

<details>
<summary>Retake the sidebar screenshots</summary>

For the iPhone captures, run `mise ios uitest LayoutTests/testDraggingAProjectMovesItsThreadsAndKeepsFolds LayoutTests/testAProjectFoldsAcrossItsHeadingAndKeepsWhatIsOpen ThreadTests/testFoldingChatsKeepsTheOpenChatAndThePickerCanStillSeeOthers ThreadTests/testGroupChatsAndChooseMain`. The screenshots are in `target/ios-uitest/shots`.

For the desktop sequence, open a debug build with `--mock --instant --size 980x730`. Capture the sidebar while hovering over **acme-web**, while dragging its header over **calc**, and after dropping it.

</details>

## Thread order in projects and Chats

Sending a message in a top-level thread moves it to the top of its project. Chats follow the same rule within **Chats**. Project headers and pinned threads stay in place. Subthreads stay under their parent, and sending in a subthread leaves the parent in place.

Opening a thread or receiving an agent reply leaves the order unchanged. A new thread starts at its creation time. Messages sent from another paired device count when their history arrives.

![On Mac, opening Launch plan leaves it third in Chats. Sending a message moves it to the top.](docs/customizations/mac-chat-order.png)

The [send cache](crates/meh-client/src/copies/sends.rs) tracks user messages with a device and no thread sender. The [sidebar](crates/meh-client/src/sidebar.rs) uses this time for the customized view. General activity time would move rows during agent steps, plans, replies and subthread updates.

**Check** Try this in a project and again in **Chats**. Send in A, then B. Open A, send in one of its subthreads and let the agent finish. B should stay above A. Send in A and confirm it moves above B. Reopen the app and reconnect. Older history arriving late must not undo the latest send. Check that pinned chats and project threads stay in their own sections.

## Synced chat groups

On Mac, Command-click individual chats or Shift-click a range, then drag the selection onto the main chat. On a phone, long press a chat, choose **Group chats**, select the chats, tap **Next** and choose the main chat. The main chat remains clickable. Use its chevron to collapse or expand, and the context menu to ungroup.

![On iPhone, select Release notes and Launch plan, then tap Next (2). Choosing Launch plan as the main chat puts Release notes under it.](docs/customizations/iphone-group.png)

Update the gateway and each app to sync group membership and child order across paired devices. Each app imports its existing groups as the chats become available. If two devices had grouped a chat differently, the first group the gateway accepts keeps it. Offline edits stay on the device through restarts and sync on reconnect. The gateway applies moves in the order it receives them. An ungroup action removes only the memberships that device saw. With an older gateway, edits stay local until the gateway update.

A group has one main chat and can’t contain another group. Adding a chat expands the group. Grouping organizes existing chats without changing history, permissions, agent context or actual subthread relationships. The newest user send in any eligible member sets the position of the group. The main chat stays first and the children keep their order. If a child chat is open when you collapse its group, that chat stays visible.

**Check** Group B and C under A. Check the order on a second device. Move B offline, restart, reconnect and verify both devices agree. Move B back. Send in C and verify the group rises together. Collapse and restart. Check the fold state, keyboard navigation and the visible selection. Pin or archive a member and confirm it disappears from the group without duplicate rows. Ungroup and confirm each chat is still accessible. Reject cycles and nested groups. See [group rules](crates/meh-link/src/api/chat_groups.rs), [offline sync](crates/meh-client/src/board/groups.rs), [Mac selection](crates/meh-app/src/sidebar/selection.rs) and [phone tests](crates/meh-phone/src/phone/tests.rs).

## Send now

On Mac, press **Control + Return** while the agent is busy to request immediate delivery. Ordinary Return still queues and Command + Return inserts a newline. On a phone, use **Send now** above the draft while the agent is busy. The normal arrow still queues.

![On iPhone, Send now appears above the draft while the agent is working. The arrow at the bottom right queues the message.](docs/customizations/iphone-send-now.png)

Follow the existing interrupt behavior. Track the new message ID even when earlier messages are pending. Keep the queue in order and preserve running commands when the agent supports it. Never bypass attachment checks or turn a pending send into an answer to a newly arrived question.

**Check** Try an idle chat, a busy chat with one earlier queued message, an attachment still loading, and a question arriving during a send. On Mac, focus the empty composer and press **Control + Return** twice quickly. With eligible messages queued, expect one **Send all now** action that keeps running commands when supported. With nothing queued, expect no action. Confirm no lost or duplicated messages. See [Mac composer](crates/meh-app/src/composer.rs), [shared send logic](crates/meh-client/src/board.rs), [phone actions](crates/meh-phone/src/phone.rs), [iOS tests](ios/UITests/ThreadTests.swift) and [Android composer](android/app/src/main/java/tools/meh/phone/Composer.kt).

## Replies on Mac and iOS

On Mac, right-click your message or an agent response and choose **Reply**. On iOS, swipe right on the message or hold its text and choose **Reply to message**. To quote only part of a message on either platform, select the text and choose **Reply**.

![On Mac, Reply appears below Copy message when you right-click a message.](docs/customizations/mac-reply.png)

The preview shows who wrote the text. **×** removes the quote and keeps what you typed. Each thread keeps its own quote until you send, cancel or quit the app. The agent receives the quoted text and your reply in one message.

![On iPhone, choosing Reply with “why” selected quotes only that word above the draft.](docs/customizations/iphone-reply.png)

**Check** Try a folded message and an excerpt. Switch threads and come back. Cancel a quote with a draft in place. Send a reply with an attachment, then use **Send now** with another message queued. If a question appears before you send, the composer keeps the reply until you answer or dismiss the question.

## App identity and builds

Keep the teal and mint [Mac icon](crates/meh-app/icons/meh.icns) and [iPhone icons](ios/Meh/Assets.xcassets/AppIcon.appiconset). Check default, dark and tinted appearances after any asset regeneration.

![Preview of the Mac icon and the default, dark and tinted iPhone artwork, from left to right.](docs/customizations/app-icons.png)

These are local packaging choices. A stock build from this branch does not automatically reproduce them.

| Platform | What to preserve |
| --- | --- |
| Mac | One custom app named **meh Justin**, bundle ID `com.justinyahin.meh.groups`. Compile with release optimizations on the dev update channel. Keep the official app separate. Both Mac copies share a running instance, so quit one before launching the other. |
| iPhone | **meh Justin**, bundle ID `com.justinyahin.meh.phone` and extension suffix `.push`. Preserve the signing team and isolated keychain so updates retain pairing. The current local build has no APNs push notifications. It pairs separately from the official app. |

<details>
<summary>Retake the chat screenshots and refresh the icon preview</summary>

On Mac, launch the debug build with `--mock --scenario chats --instant --theme meh_light --size 980x730`. Capture **Chats** after opening **Launch plan** and again after sending a message there. For **Reply**, open the desktop conversation test page with the `finished` fixture and right-click the first user message.

For the iPhone screenshots, run `mise ios uitest ThreadTests/testGroupChatsAndChooseMain ThreadTests/testSendNowFromBusyComposer ThreadTests/testHoldingAMessageCopiesAllOfIt ThreadTests/testReplyToSelectionFocusesTheComposerAndCancelKeepsTheDraft`. Use the selection, group, busy composer, message menu and reply preview in `target/ios-uitest/shots`.

For the icon preview, export the Mac icon with `sips -s format png crates/meh-app/icons/meh.icns --out /tmp/meh-mac.png`. Place it beside `icon.png`, `icon-dark.png` and `icon-tinted.png` from the iPhone icon set.

</details>

## Before bringing in an upstream release

1. Branch from the current `justin` tip and record the upstream release tag. Compare behavior even when Git reports a clean merge.
2. Check the sidebar and composer on each platform. Run the focused client and phone tests, including group order, reconnect, queued delivery and attachment handling. Run the iOS UI tests `testGroupChatsAndChooseMain` and `testSendNowFromBusyComposer`.
3. Repeat the checks above on optimized builds. Compare switching between short and long conversations. The initial fork uses release optimizations and does not include a separate backport of upstream's later long-thread paging work.
4. Check icons, signing, pairing and synced groups before replacing an installed copy. Record any skipped checks and update this guide when behavior changes.
