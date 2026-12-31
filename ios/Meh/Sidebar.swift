import SwiftUI

struct HeardFound: Equatable, Sendable {
    let typed: String
    let groups: [FoundGroup]
}

struct FoundGroup: Identifiable, Equatable, Sendable {
    let name: String
    let found: [Found]
    var id: String { name }
}

struct Found: Identifiable, Equatable, Sendable {
    let id: Int
    let title: String
    let detail: String
    let age: String
    let icon: String?
    let isArchived: Bool
    let state: RowState
    let working: Bool
    let place: Place?
    let project: String?

    var said: String {
        [title, isArchived ? "Archived" : "", detail, age].filter { !$0.isEmpty }.joined(separator: ", ")
    }
}

struct Sidebar: View {
    enum Form {
        case drawer
        case column(hide: () -> Void)
        case beside
        case page
    }

    fileprivate static let toIcon: CGFloat = 7
    fileprivate static let face: CGFloat = 18
    fileprivate static let toIconAlone = toIcon + (face - Size.iconAlone) / 2
    fileprivate static let toWords: CGFloat = 33

    let place: Place
    let form: Form
    @Binding var isLooking: Bool
    let choose: (Place) -> Void
    @State private var selection: Set<String>?
    @State private var drag: ProjectDrag?
    @State private var listFrame: CGRect = .zero
    @State private var choosingMain = false
    @State private var looking = ""
    @FocusState private var searching: Bool
    @State private var found: [FoundGroup] = []
    @State private var showsReachability = false
    @Environment(Gateway.self) private var gateway
    @Environment(\.look) private var look
    @Environment(\.bottomLine) private var bottomLine
    @Environment(\.textScale) private var scale

    private var whenThreadsShow: String {
        if case .suspended = gateway.standing { return "Threads will show up once this \(Platform.device) is resumed." }
        return "Threads will show up once \(gateway.gatewayName ?? "your gateway") is back."
    }

    private var gutter: EdgeInsets {
        if case .column = form { return EdgeInsets() }
        return EdgeInsets(top: 0, leading: 8, bottom: 0, trailing: 8)
    }
    private var hide: (() -> Void)? {
        if case .column(let hide) = form { hide } else { nil }
    }
    private var isPage: Bool {
        if case .page = form { true } else { false }
    }
    private var hasNewThread: Bool {
        switch form {
        case .drawer, .column: true
        case .beside, .page: false
        }
    }
    private var hasTyped: Bool { !looking.trimmingCharacters(in: .whitespaces).isEmpty }
    private var isInSettings: Bool {
        switch place {
        case .settings, .usage, .profiles, .profile, .devices, .device, .speech, .about, .credits, .licenses: true
        default: false
        }
    }

    var body: some View {
        if let selection {
            chatPicker(selection).padding(gutter)
                .onAppear { gateway.tell(["ask": "selecting_chats", "on": true]) }
                .onDisappear { gateway.tell(["ask": "selecting_chats", "on": false]) }
        } else {
            sidebar
        }
    }

    private func chatPicker(_ selected: Set<String>) -> some View {
        let chats = gateway.sections.flatMap { $0.rows }.filter { $0.chatRole != nil }
        let picked = chats.filter { selected.contains($0.thread) }
        let main = picked.first { $0.chatRole == "main" }
        let choices = picked.filter { $0.chatRole != "member" && (main == nil || main?.thread == $0.thread) }
        return VStack(spacing: 8) {
            HStack {
                PlainButton(words: choosingMain ? "Back" : "Cancel") {
                    if choosingMain { choosingMain = false } else { selection = nil }
                }
                Spacer()
                if !choosingMain {
                    PlainButton(words: "Next (\(picked.count))") { choosingMain = true }
                        .disabled(picked.count < 2 || choices.isEmpty)
                }
            }
            Text(choosingMain ? "Choose main chat" : "Select chats").font(.threadTitle)
            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(choosingMain ? choices : chats) { row in
                        let checked = selected.contains(row.thread)
                        Button {
                            if choosingMain {
                                let children = picked.map { $0.thread }.filter { $0 != row.thread }
                                gateway.tell(["ask": "group_chats", "thread": row.thread, "chats": children])
                                selection = nil
                                choosingMain = false
                            } else if checked {
                                selection?.remove(row.thread)
                            } else {
                                selection?.insert(row.thread)
                            }
                        } label: {
                            HStack {
                                if !choosingMain {
                                    Image(systemName: checked ? "checkmark.circle.fill" : "circle")
                                }
                                Text(row.title).font(.threadTitle)
                                Spacer()
                            }
                            .frame(minHeight: 48)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .named(row.title)
                        .disabled(choosingMain ? picked.count < 2 : main != nil && row.chatRole == "main" && !checked)
                        .accessibilityAddTraits(checked && !choosingMain ? .isSelected : [])
                    }
                }
            }
        }
        .foregroundStyle(look.text)
    }

    private var sidebar: some View {
        VStack(spacing: 0) {
            if isLooking { jump } else { head }
            if !hasTyped, hasNewThread {
                Line(icon: "plus", words: "New thread", isOn: place == .newThread) { go(.newThread) }
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    if !hasTyped {
                        let indices = Dictionary(uniqueKeysWithValues: projects.enumerated().map { ($1.id, $0) })
                        ForEach(gateway.sections) { section in
                            rows(of: section, index: indices[section.id], count: indices.count)
                        }
                        if gateway.hasView && gateway.sections.isEmpty {
                            if gateway.isSynced {
                                Text("No threads yet.")
                                    .font(.threadTitle)
                                    .foregroundStyle(look.quiet)
                                    .padding(Self.toIcon)
                            } else if gateway.standing == .connecting {
                                HStack(spacing: 8) {
                                    ProgressView().controlSize(.small)
                                    Text("Loading threads…")
                                        .font(.threadTitle)
                                        .foregroundStyle(look.quiet)
                                }
                                .padding(Self.toIcon)
                            } else {
                                Text(whenThreadsShow)
                                    .font(.threadTitle)
                                    .foregroundStyle(look.quiet)
                                    .padding(Self.toIcon)
                            }
                        }
                    } else {
                        ForEach(found) { rows(of: $0) }
                        if found.isEmpty {
                            Text("No matches.")
                                .font(.threadTitle)
                                .foregroundStyle(look.quiet)
                                .padding(Self.toIcon)
                        }
                    }
                }
                .padding(.bottom, Self.toIcon)
            }
            .onGeometryChange(for: CGRect.self, of: { $0.frame(in: .global) }) { frame in
                listFrame = frame
                drag = nil
            }
            .opacity(drag == nil ? 1 : 0)
            .accessibilityHidden(drag != nil)
            .overlay(alignment: .top) {
                if let drag { compactProjects(drag) }
            }
            .clipped()
            .onChange(of: projects.map(\.id)) { drag = nil }
            .onDisappear { drag = nil }
            .scrollIndicators(.hidden)
            .scrollDismissesKeyboard(.immediately)
            if !isLooking, !isPage {
                HStack(spacing: 2) {
                    Line(icon: "settings", words: "Settings", isOn: isInSettings) {
                        go(.settings)
                    }
                    if let cutOff = gateway.cutOff {
                        ReachabilityButton(name: cutOff, waiting: gateway.outboxWaiting, isOn: showsReachability) {
                            showsReachability = true
                        }
                    }
                    Bell(isOn: place == .notifications) { go(.notifications) }
                        .padding(.trailing, Self.markColumn)
                }
                .frame(minHeight: TalkSize.besideOthers.holding(scale).height)
                .padding(.top, 4)
                .padding(.bottom, bottomLine ?? 0)
                .sheet(isPresented: $showsReachability) {
                    ReachabilitySheet()
                        .environment(gateway)
                        .environment(\.look, look)
                        .presentationDetents([.height(scale.holds(290)), .medium])
                        .presentationDragIndicator(.visible)
                }
            }
        }
        .padding(gutter)
        .ignoresSafeArea(isLooking ? [] : .keyboard, edges: .bottom)
        .task(id: Asks(typed: looking, isOnline: gateway.standing == .online)) { await search() }
        .onChange(of: gateway.found) { _, heard in show(heard) }
        .onChange(of: isLooking) { if !isLooking { stopLooking() } }
        .onAppear {
            if let typed = Shot.asked?.typed { (looking, isLooking) = (typed, true) }
        }
    }

    private var projects: [SidebarSection] {
        guard !isLooking, !hasTyped, selection == nil else { return [] }
        return gateway.sections.filter { $0.draggable == true && $0.project != nil }
    }

    private func move(_ source: Int, to target: Int) {
        let list = projects
        guard list.indices.contains(source), list.indices.contains(target),
              let from = list[source].project, let to = list[target].project else { return }
        gateway.tell(["ask": "move_project", "source": from, "target": to, "after": target > source])
    }

    private func hold(_ index: Int, toggle: @escaping () -> Void) -> ProjectHold {
        ProjectHold(frame: listFrame, tap: toggle) { point in
            drag = ProjectDrag(source: index, count: projects.count, size: listFrame.size, height: scale.holds(44), at: point)
        } changed: { point in
            drag?.point = point
        } ended: { point in
            defer { drag = nil }
            guard let point, var drop = drag else { return }
            drop.point = point
            if let target = drop.target { move(drop.source, to: target) }
        }
    }

    private func compactProjects(_ held: ProjectDrag) -> some View {
        VStack(spacing: 0) {
            ForEach(Array(projects.enumerated()), id: \.element.id) { index, section in
                let selected = index == held.source
                HStack(spacing: 6) {
                    Icon(name: "chevron-right", size: 14)
                    Text(section.name)
                        .font(.sans(Size.besideTitle, .semibold))
                        .lineLimit(1)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    if selected { Image(systemName: "line.3.horizontal") }
                }
                .foregroundStyle(selected ? look.text : look.quiet)
                .padding(.horizontal, Self.toIcon)
                .frame(height: held.height)
                .background(selected ? look.pick : .clear, in: RoundedRectangle(cornerRadius: Rounded.card))
                .overlay(alignment: index > held.source ? .bottom : .top) {
                    if index == held.target { Rectangle().fill(look.news).frame(height: 2) }
                }
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .offset(y: held.top)
        .allowsHitTesting(false)
        .task(id: held.scrollStep != 0) {
            while let current = drag, current.scrollStep != 0 {
                do { try await Task.sleep(for: .milliseconds(33)) } catch { return }
                drag?.top += current.scrollStep
            }
        }
    }

    private func rows(of section: SidebarSection, index: Int?, count: Int) -> some View {
        let isPinned = section.project == nil
        return VStack(alignment: .leading, spacing: Size.betweenThreads) {
            if let project = section.project, let folded = section.folded {
                let toggle = {
                    gateway.tell(["ask": "fold_project", "project": project, "chats": section.draggable == false, "folded": !folded])
                }
                let button = Button(action: toggle) {
                    HStack(spacing: 6) {
                        Icon(name: folded ? "chevron-right" : "chevron-down", size: 14)
                        heading(section.name)
                            .frame(maxWidth: .infinity, alignment: .leading)
                        if let hidden = section.hides {
                            StateMark(state: hidden.state, working: hidden.working)
                        }
                    }
                    .foregroundStyle(look.quiet)
                    .padding(.horizontal, Self.toIcon)
                    .padding(.top, Size.aboveProject)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(.isHeader)
                .accessibilityLabel(section.name)
                .accessibilityValue((folded ? "Folded" : "Unfolded") + (section.hides.map { ", " + $0.says } ?? ""))
                .named("Fold project " + section.name)
                if let index, count > 1 {
                    button
                        .overlay { hold(index, toggle: toggle).accessibilityHidden(true) }
                        .accessibilityActions {
                            if index > 0 { Button("Move up") { move(index, to: index - 1) } }
                            if index + 1 < count { Button("Move down") { move(index, to: index + 1) } }
                        }
                } else {
                    button
                }
            } else if !isPinned {
                heading(section.name)
                    .padding(.horizontal, Self.toIcon)
                    .padding(.top, Size.aboveProject)
            }
            ForEach(section.rows) { row in
                RowView(row: row, selectChat: { selection = [row.thread] }, isPin: isPinned && row.depth == 0, isOpen: place == .thread(row.thread)) {
                    go(.thread(row.thread))
                } fold: {
                    gateway.tell(["ask": "fold", "thread": row.thread, "folded": !row.folded])
                }
            }
        }
        .padding(.top, isPinned ? Size.abovePins : 0)
    }

    private func rows(of group: FoundGroup) -> some View {
        VStack(alignment: .leading, spacing: Size.betweenThreads) {
            heading(group.name)
                .padding(.horizontal, Self.toIcon)
            ForEach(group.found) { found in
                FoundRow(found: found) { open(found) }
            }
        }
        .padding(.top, Size.aboveProject)
    }

    private func heading(_ name: String) -> some View {
        Text(name)
            .font(.sans(Size.besideTitle, .semibold))
            .foregroundStyle(look.quiet)
            .lineLimit(1)
            .holdsText(Size.project)
            .accessibilityAddTraits(.isHeader)
    }

    private func open(_ found: Found) {
        guard let place = found.place else { return }
        if let project = found.project {
            UserDefaults.standard.set(project, forKey: NewThreadScreen.lastProject)
            gateway.tell(["ask": "compose", "project": project])
        }
        go(place)
    }

    private func go(_ chosen: Place) {
        stopLooking()
        choose(chosen)
    }

    private func stopLooking() {
        searching = false
        isLooking = false
        looking = ""
    }

    private struct Asks: Equatable {
        let typed: String
        let isOnline: Bool
    }

    private func search() async {
        if hasTyped { try? await Task.sleep(for: .milliseconds(120)) }
        guard !Task.isCancelled else { return }
        let typed = looking.trimmingCharacters(in: .whitespaces)
        guard !typed.isEmpty else {
            (found, gateway.found) = ([], nil)
            return
        }
        gateway.tell(["ask": "jump", "typed": typed])
    }

    private func show(_ heard: HeardFound?) {
        let typed = looking.trimmingCharacters(in: .whitespaces)
        guard let heard, heard.typed == typed else { return }
        found = heard.groups
    }

    static func read(_ groups: [[String: Any]]) -> [FoundGroup] {
        groups.map { group in
            let its = group["found"] as? [[String: Any]] ?? []
            return FoundGroup(name: group["name"] as? String ?? "", found: its.enumerated().map(Self.read))
        }
    }

    private static func read(_ at: Int, _ one: [String: Any]) -> Found {
        let place = one["place"] as? [String: Any] ?? [:]
        let goes: Place? =
            if place["page"] != nil { .page(Where(place)) }
            else if let thread = place["thread"] as? String { .thread(thread) }
            else if place["new_thread"] != nil || place["project"] != nil { .newThread }
            else if place["usage"] != nil { .usage }
            else if let profile = place["profile"] as? String { .profile(profile) }
            else if let settings = place["settings"] as? String {
                switch settings {
                case "Devices": .devices
                case "Profiles": .profiles
                default: .settings
                }
            }
            else if place["notifications"] != nil { .notifications }
            else { nil }
        return Found(
            id: at,
            title: one["title"] as? String ?? "",
            detail: one["detail"] as? String ?? "",
            age: one["age"] as? String ?? "",
            icon: one["icon"] as? String,
            isArchived: one["archived"] as? Bool ?? false,
            state: (one["state"] as? String).flatMap(RowState.init(rawValue:)) ?? .quiet,
            working: one["working"] as? Bool ?? false,
            place: goes,
            project: place["page"] == nil ? place["project"] as? String : nil
        )
    }

    private var head: some View {
        let size = isPage ? Size.nameByCamera : Size.name
        let larger = size / Size.name
        return HStack(spacing: (Self.toWords - Self.toIcon - Self.face) * larger) {
            Icon(name: "meh-face", size: Self.face * larger).foregroundStyle(look.text)
            Text("meh")
                .font(.name(size, tight: 0.03))
                .foregroundStyle(look.text)
                .accessibilityAddTraits(.isHeader)
                .named("Logo")
            Spacer(minLength: 0)
            HStack(spacing: 0) {
                if !isPage { IconButton(icon: "search", name: "Jump to anything") { isLooking = true } }
                if let hide { IconButton(icon: "panel-left", name: "Hide the sidebar", action: hide) }
            }
            .padding(.trailing, Self.markColumn)
        }
        .padding(.leading, Self.toIcon)
        .onTopLine(height: Size.bar)
    }

    private static let markColumn = 15 - Size.row / 2

    private var jump: some View {
        HStack(spacing: Self.toWords - Self.toIconAlone - Size.iconAlone) {
            Icon(name: "search", size: Size.iconAlone).foregroundStyle(look.quiet)
            TextField("Jump to anything", text: $looking, prompt: Text("Jump to anything").foregroundStyle(look.quiet))
                .font(.threadTitle)
                .foregroundStyle(look.text)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.go)
                .onSubmit {
                    if let first = found.first?.found.first { open(first) }
                }
                .focused($searching)
                .named("Jump to anything")
            IconButton(icon: "x", name: "Stop looking", action: stopLooking)
                .padding(.trailing, Self.markColumn)
        }
        .padding(.leading, Self.toIconAlone)
        .holdsText()
        .background(look.isDark ? look.raise : look.ink, in: RoundedRectangle(cornerRadius: Rounded.card))
        .onTopLine(height: Size.bar)
        .onAppear { searching = Shot.asked == nil }
        .onChange(of: searching) {
            if !searching && looking.isEmpty { isLooking = false }
        }
    }
}

private struct ReachabilityButton: View {
    let name: String
    let waiting: Int
    let isOn: Bool
    let action: () -> Void
    @Environment(\.look) private var look

    private var label: String {
        waiting > 0 ? "\(name), \(waiting) waiting" : name
    }

    var body: some View {
        Button(action: action) {
            HStack(spacing: 4) {
                Icon(name: "unplug", size: Size.iconAlone)
                    .foregroundStyle(isOn ? look.text : look.quiet)
                    .overlay {
                        StateMark(state: .failed)
                            .background { Circle().fill(isOn ? look.pick : look.rail).frame(width: 11, height: 11) }
                            .offset(x: 8, y: -8)
                            .allowsHitTesting(false)
                    }
                if waiting > 0 {
                    Text("\(waiting)")
                        .font(.besideTitle)
                        .monospacedDigit()
                        .foregroundStyle(look.quiet)
                }
            }
            .padding(.horizontal, waiting > 0 ? 8 : 0)
            .frame(minWidth: Size.row)
            .holdsText()
            .background(isOn ? look.pick : .clear, in: RoundedRectangle(cornerRadius: Rounded.card))
            .contentShape(Rectangle())
        }
        .buttonStyle(Press())
        .accessibilityLabel(label)
        .named("Reachability")
    }
}

private struct ReachabilitySheet: View {
    @State private var retrying = false
    @Environment(Gateway.self) private var gateway
    @Environment(\.look) private var look
    @Environment(\.dismiss) private var dismiss

    private var headline: String {
        if !gateway.isNetworkSatisfied { return "No internet connection" }
        return gateway.cutOff ?? "Gateway offline"
    }

    private var detail: String {
        if !gateway.isNetworkSatisfied {
            return "meh will reconnect automatically once this \(Platform.device) is back online."
        }
        switch gateway.standing {
        case .offline(let why), .suspended(let why), .tooOld(let why):
            return why
        default:
            return ""
        }
    }

    private var canRetry: Bool {
        if case .tooOld = gateway.standing { return false }
        return true
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 8) {
                StateMark(state: .failed)
                Text(headline)
                    .font(.barTitle)
                    .foregroundStyle(look.text)
            }
            .padding(.bottom, 6)

            if !detail.isEmpty {
                Text(detail)
                    .font(.control)
                    .foregroundStyle(look.quiet)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.bottom, 14)
            }

            VStack(spacing: 0) {
                detailRow("This \(Platform.device)", value: gateway.networkLabel)
                if let address = gateway.gatewayAddress {
                    detailRow("Address", value: address, isMono: true)
                }
                if let lastHeard = gateway.lastHeardAt {
                    detailRow("Last heard", value: lastHeard.formatted(.relative(presentation: .named)))
                }
                if gateway.outboxWaiting > 0 {
                    let count = gateway.outboxWaiting
                    detailRow("Waiting", value: count == 1 ? "1 message" : "\(count) messages")
                }
            }
            .padding(.vertical, 6)
            .overlay(alignment: .top) { Rectangle().fill(look.line.opacity(0.6)).frame(height: 1) }
            .overlay(alignment: .bottom) { Rectangle().fill(look.line.opacity(0.6)).frame(height: 1) }

            Spacer(minLength: 14)

            if canRetry {
                Button {
                    retry()
                } label: {
                    Group {
                        if retrying {
                            ProgressView().controlSize(.small).tint(look.ink)
                        } else {
                            Text("Try again").font(.sans(Size.control, .semibold))
                        }
                    }
                    .foregroundStyle(look.ink)
                    .frame(maxWidth: .infinity)
                    .holdsText()
                    .background(look.text, in: RoundedRectangle(cornerRadius: Rounded.card))
                }
                .buttonStyle(Press())
                .disabled(retrying)
                .named("Try again")
            }
        }
        .padding(.horizontal, Layout.margin)
        .padding(.top, 20)
        .padding(.bottom, Layout.margin)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(look.ink)
        .onChange(of: gateway.standing) {
            if gateway.standing == .online { dismiss() }
        }
    }

    private func detailRow(_ name: String, value: String, isMono: Bool = false) -> some View {
        BesideOrBelow(alignment: .firstTextBaseline, spacing: 12) {
            Text(name)
                .font(.note)
                .foregroundStyle(look.quiet)
        } second: {
            Text(value)
                .font(isMono ? .mono(Size.note) : .note)
                .foregroundStyle(look.text)
                .lineLimit(1)
                .truncationMode(.middle)
        }
        .padding(.vertical, 5)
    }

    private func retry() {
        retrying = true
        gateway.lookAgain()
        Task {
            try? await Task.sleep(for: .milliseconds(1200))
            retrying = false
        }
    }
}

private struct Line: View {
    let icon: String
    let words: String
    let isOn: Bool
    var needsYou = false
    let action: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        Button(action: action) {
            HStack(spacing: Sidebar.toWords - Sidebar.toIconAlone - Size.iconAlone) {
                Icon(name: icon, size: Size.iconAlone).foregroundStyle(look.quiet)
                Text(words)
                    .font(.threadTitle)
                    .foregroundStyle(isOn ? look.text : look.quiet)
                Spacer(minLength: 0)
                if needsYou {
                    StateMark(state: .needsYou)
                }
            }
            .padding(.leading, Sidebar.toIconAlone)
            .padding(.trailing, 7)
            .holdsText(Size.thread)
            .background(isOn ? look.pick : .clear, in: RoundedRectangle(cornerRadius: Rounded.card))
            .contentShape(Rectangle())
        }
        .buttonStyle(Press())
        .accessibilityAddTraits(isOn ? .isSelected : [])
        .named(words)
    }
}

private struct RowView: View {
    private static let indent: CGFloat = 20

    let row: SidebarRow
    let selectChat: () -> Void
    @Environment(Gateway.self) private var gateway
    let isPin: Bool
    let isOpen: Bool
    let action: () -> Void
    let fold: () -> Void
    @Environment(\.textScale) private var scale
    @Environment(\.look) private var look

    private var isTop: Bool { row.depth == 0 }
    private var isLast: Bool { !isTop && !row.goesOn }
    private var height: CGFloat { isTop ? Size.thread : Size.subthread }
    private var around: CGFloat { isTop ? 4 : 1 }
    private var below: CGFloat { isTop && row.goesOn ? 0 : around }
    private var toWords: CGFloat { (row.groupFolded == nil ? Sidebar.toIcon : Sidebar.toWords) + Self.indent * CGFloat(row.depth) }

    var body: some View {
        let rest = isTop ? look.thread : look.quiet
        Button(action: action) {
            HStack(spacing: 6) {
                HStack(spacing: 0) {
                    Text(row.title)
                        .font(.sans(Size.threadTitle, row.forYou ? .semibold : .regular))
                        .foregroundStyle(isOpen || row.forYou ? look.text : rest)
                        .lineLimit(1)
                    if row.canFold {
                        Color.clear
                            .frame(width: FoldButton.width, height: 1)
                            .anchorPreference(key: ArrowPlace.self, value: .center) { $0 }
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                if let project = row.beside {
                    Beside(words: project).frame(maxWidth: scale.holds(96), alignment: .trailing).fixedSize(horizontal: true, vertical: false)
                }
                if !row.detail.isEmpty {
                    HStack(spacing: 4) {
                        if let pr = row.pr { PullRequestIcon(pr: pr) }
                        Beside(words: row.detail)
                    }
                    .fixedSize()
                }
                if isPin && row.state == .quiet {
                    Icon(name: "pin", size: 12)
                        .foregroundStyle(look.faint)
                        .frame(width: 16)
                } else if row.state != .quiet {
                    StateMark(state: row.state, working: row.working)
                }
            }
            .padding(.leading, toWords)
            .padding(.trailing, 7)
            .holdsText(height - around * 2)
            .background {
                RoundedRectangle(cornerRadius: Rounded.control)
                    .fill(isOpen ? look.pick : .clear)
            }
            .overlay(alignment: .leading) {
                if !isTop {
                    Icon(name: "bent-line")
                        .foregroundStyle(look.branch)
                        .padding(.leading, toWords - Self.indent + 1)
                }
            }
            .padding(.top, around)
            .padding(.bottom, below)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .contextMenu {
            ThreadMenu(thread: row.thread)
            if let role = row.chatRole {
                Button("Group chats…", action: selectChat).named("Group chats")
                if role != "chat" {
                    Button("Ungroup") { gateway.tell(["ask": "ungroup_chat", "thread": row.thread]) }.named("Ungroup")
                }
            }
        }
        .accessibilityLabel(row.said)
        .named(row.title)
        .overlay(alignment: .leading) {
            if let folded = row.groupFolded {
                Button {
                    gateway.tell(["ask": "toggle_group", "thread": row.thread, "folded": !folded])
                } label: {
                    Icon(name: folded ? "chevron-right" : "chevron-down", size: 14)
                        .foregroundStyle(look.quiet)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .offset(x: -6)
                .named((folded ? "Expand " : "Collapse ") + row.title)
            }
        }
        .overlayPreferenceValue(ArrowPlace.self) { place in
            GeometryReader { row in
                if let place { FoldButton(row: self.row, action: fold).position(row[place]) }
            }
        }
        .padding(.bottom, isLast ? Size.belowFamily : 0)
    }
}

private struct ArrowPlace: PreferenceKey {
    static let defaultValue: Anchor<CGPoint>? = nil

    static func reduce(value: inout Anchor<CGPoint>?, nextValue: () -> Anchor<CGPoint>?) {
        value = value ?? nextValue()
    }
}

private struct FoldButton: View {
    static let width: CGFloat = 28
    private static let arrow: CGFloat = 14

    let row: SidebarRow
    let action: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        Button(action: action) {
            Icon(name: "chevron-down", size: Self.arrow)
                .rotationEffect(.degrees(row.folded ? -90 : 0))
                .animation(Motion.quick, value: row.folded)
                .foregroundStyle(look.faint)
                .frame(width: Self.width, height: Size.thread)
                .contentShape(Rectangle())
        }
        .buttonStyle(Press())
        .accessibilityLabel("Subthreads of \(row.title)")
        .accessibilityValue(row.folded ? "Folded" : "Unfolded")
        .named("Fold \(row.title)")
    }
}

private struct Beside: View {
    let words: String
    @Environment(\.look) private var look

    var body: some View {
        Text(words)
            .font(.besideTitle)
            .monospacedDigit()
            .foregroundStyle(look.faint)
            .lineLimit(1)
    }
}

private struct FoundRow: View {
    let found: Found
    let action: () -> Void
    @Environment(\.textScale) private var scale
    @Environment(\.look) private var look

    var body: some View {
        Button(action: action) {
            HStack(spacing: 8) {
                if let icon = found.icon {
                    Icon(name: icon).foregroundStyle(look.quiet)
                } else {
                    StateMark(state: found.state, working: found.working)
                }
                BesideOrBelow(spacing: 8, isApart: false) {
                    Text(found.title)
                        .font(.threadTitle)
                        .foregroundStyle(found.isArchived ? look.quiet : look.text)
                        .lineLimit(1)
                        .frame(maxWidth: .infinity, alignment: .leading)
                } second: {
                    if !found.detail.isEmpty || !found.age.isEmpty { about }
                }
            }
            .padding(.horizontal, 7)
            .holdsText(Size.thread)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(found.place == nil)
        .accessibilityLabel(found.said)
        .named(found.title)
    }

    private var about: some View {
        HStack(spacing: 8) {
            if !found.detail.isEmpty {
                Beside(words: found.detail)
                    .frame(maxWidth: scale.isLarge ? nil : 96, alignment: .trailing)
                    .fixedSize(horizontal: !scale.isLarge, vertical: false)
            }
            if !found.age.isEmpty {
                Beside(words: found.age)
                    .frame(minWidth: scale.isLarge ? nil : 28, alignment: .trailing)
                    .layoutPriority(1)
            }
        }
    }
}
