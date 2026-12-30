import SwiftUI
import TengpanKit

struct AssistantPage: View {
    @Environment(AppModel.self) private var m
    @State private var text = ""
    @State private var wipe = false
    /// 一次只排最近的这么多条，更早的点一下再展开。不用懒加载：高度会变的长卡片放进懒加载的列表里，滚动时会反复重排，把界面卡死
    @State private var shown = 20
    private let presets = ["帮我腾出 30 GB，这一周改过的项目别动", "哪些东西最占地方，又最不值得留？", "只清不用重做的缓存，能腾出多少？"]
    var body: some View {
        if !m.aiReady || !m.cfg.caps.tools {
            VStack(spacing: 14) {
                ContentUnavailableView("AI 助手还不能用", systemImage: "sparkles", description: Text(!m.cfg.enabled ? "AI 是关着的。不开也能用全部清理功能。" : !m.hasKey && m.cfg.provider != "local" ? "还没有填 API 密钥。" : !m.cfg.caps.ok ? "接口还没有测试通过。换过模型或地址后，要到设置里重新测试。" : "现在的模型不支持工具调用，不能做规划。"))
                    .frame(maxHeight: 220)
                Button("去设置") { m.page = .settings }.buttonStyle(.glassProminent).controlSize(.large)
            }.frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            let last = m.chat.last { if case .answer = $0 { true } else { false } }?.id
            ScrollViewReader { sp in
                ScrollView {
                    VStack(alignment: .leading, spacing: 16) {
                        if m.chat.isEmpty { hello } else { kept }
                        if m.chat.count > shown { Button("显示更早的对话（还有 \(m.chat.count - shown) 条）") { shown += 20 }.buttonStyle(.link).font(.caption).frame(maxWidth: .infinity) }
                        ForEach(m.chat.suffix(shown)) { bubble($0, latest: $0.id == last).id($0.id) }
                        Color.clear.frame(height: 70).id("end")
                    }.padding(24).frame(maxWidth: 780).frame(maxWidth: .infinity)
                }
                // 刚发出问题、正在查：跟到最底下。新回答出来：停在回答的开头，从结论读起
                // （等这张卡片排好再滚，而且不带动画：卡片正在逐段淡入，带动画的滚动会被打断，停在半路。滚两次：第一次时滚动区的高度有时还没算上新卡片）
                .onChange(of: m.chat.last?.id) {
                    guard let x = m.chat.last else { return }
                    if case .answer = x { Task { for ms in [80, 380] { try? await Task.sleep(for: .milliseconds(ms)); sp.scrollTo(x.id, anchor: .top) } } } else { withAnimation(.smooth) { sp.scrollTo("end", anchor: .bottom) } }
                }
                .onAppear {
                    // 从别的页面回来：回到带你过去的那条回答
                    let to = m.focusMsg
                    m.focusMsg = nil
                    if let to, let i = m.chat.firstIndex(where: { $0.id == to }) { shown = max(shown, m.chat.count - i) }
                    // 等这一页排好再滚，不然位置是按还没排好的高度算的，会滚过头
                    Task { try? await Task.sleep(for: .milliseconds(120)); if let to { sp.scrollTo(to, anchor: .top) } else if !m.chat.isEmpty { sp.scrollTo("end", anchor: .bottom) } }
                }
            }
            .overlay(alignment: .bottom) { composer }
            .confirmationDialog("清空全部对话记录？", isPresented: $wipe) { Button("清空", role: .destructive) { Task { await m.clearChat() } }; Button("取消", role: .cancel) {} } message: { Text("只删除这台 Mac 上保存的对话，不影响扫描结果和清理记录。") }
        }
    }
    private var hello: some View {
        VStack(alignment: .leading, spacing: 14) {
            Image(systemName: "sparkles").font(.system(size: 34)).foregroundStyle(Look.purple.gradient)
            Text("说说你想要什么").font(.system(size: 26, weight: .bold))
            Text("AI 只能查扫描结果和提方案，没有删除能力。回答里的按钮会带你去对应的页面，清理要在页面上由你确认。").foregroundStyle(.secondary)
            ForEach(presets, id: \.self) { p in Button { send(p) } label: { HStack { Text(p); Spacer(); Image(systemName: "arrow.up.right") }.padding(.horizontal, 14).padding(.vertical, 11).contentShape(.rect) }.buttonStyle(.plain).background(.quaternary.opacity(0.5), in: .rect(cornerRadius: 12)) }
            if let u = m.ov?.unknown, !u.isEmpty { Button { Task { await m.classify() } } label: { HStack { Text("看看规则库不认识的 \(u.count) 个目录"); Spacer(); Image(systemName: "questionmark.folder") }.padding(.horizontal, 14).padding(.vertical, 11).contentShape(.rect) }.buttonStyle(.plain).background(.quaternary.opacity(0.5), in: .rect(cornerRadius: 12)) }
        }.padding(.top, 40).rise(0)
    }
    /// 对话记录只在本机，说清楚保留多久
    private var kept: some View {
        HStack(spacing: 6) {
            Image(systemName: "internaldrive")
            Text("对话只保存在这台 Mac 上，保留 \(m.cfg.chatDays) 天。")
            Button("清空对话") { wipe = true }.buttonStyle(.link).disabled(m.thinking)
        }.font(.caption).foregroundStyle(.secondary).frame(maxWidth: .infinity)
    }
    private var composer: some View {
        HStack(spacing: 10) {
            TextField("例如：帮我腾出 20 GB，别动视频项目", text: $text).textFieldStyle(.plain).onSubmit { send(text) }
            Button { send(text) } label: { Image(systemName: m.thinking ? "ellipsis" : "arrow.up").fontWeight(.bold).symbolEffect(.variableColor, isActive: m.thinking).frame(width: 16, height: 16) }
                .buttonStyle(.glassProminent).buttonBorderShape(.circle).disabled(m.thinking || m.scan != nil || text.trimmingCharacters(in: .whitespaces).isEmpty).accessibilityLabel("发送")
        }.padding(.leading, 18).padding(.trailing, 8).padding(.vertical, 8).glassEffect(.regular.interactive(), in: .capsule).frame(maxWidth: 680).padding(.bottom, 18).padding(.horizontal, 24)
    }
    private func send(_ s: String) {
        guard !m.thinking, m.scan == nil, !s.trimmingCharacters(in: .whitespaces).isEmpty else { return }
        text = ""
        Task { await m.ask(s) }
    }

    @ViewBuilder private func bubble(_ x: Msg, latest: Bool) -> some View {
        switch x {
        case .me(_, _, let s): HStack { Spacer(minLength: 80); Text(s).textSelection(.enabled).padding(.horizontal, 14).padding(.vertical, 9).foregroundStyle(.white).background(Look.blue.gradient, in: .rect(cornerRadius: 16)) }
        case .work(_, let steps, let done):
            VStack(alignment: .leading, spacing: 6) {
                ForEach(Array(steps.enumerated()), id: \.offset) { i, s in
                    let busy = !done && i == steps.count - 1
                    HStack(spacing: 8) { if busy { ProgressView().controlSize(.mini).frame(width: 14) } else { Image(systemName: "checkmark").font(.caption.bold()).foregroundStyle(Look.green).frame(width: 14) }; Text(s) }.font(.callout).foregroundStyle(.secondary).transition(.opacity.combined(with: .offset(y: 6)))
                }
                if steps.isEmpty && !done { ProgressView().controlSize(.small) }
            }
        case .oops(_, _, let s, let retry):
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                Label(s, systemImage: "exclamationmark.triangle").foregroundStyle(Look.orange).textSelection(.enabled)
                if let retry { Button("重试") { Task { await m.ask(retry) } }.disabled(m.thinking || m.scan != nil) }
            }
        case .answer(let id, let a): AnswerCard(id: id, a: a, latest: latest, fresh: m.freshAnswer == id)
        }
    }
}

/// 把带 ** 和强调标记的文字变成可显示的样子：加粗只有一种，强调的数字用强调色。
func rich(_ s: String) -> AttributedString {
    var out = AttributedString()
    for r in Answer.runs(s) {
        var a = AttributedString(r.text)
        if r.bold || r.accent { a.inlinePresentationIntent = .stronglyEmphasized }
        if r.accent { a.foregroundColor = Look.blue }
        out += a
    }
    return out
}

/// 一行放不下就换行
struct Flow: Layout {
    var spacing: CGFloat = 8
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize { place(proposal.width ?? .infinity, subviews).0 }
    func placeSubviews(in b: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for (v, p) in zip(subviews, place(b.width, subviews).1) { v.place(at: CGPoint(x: b.minX + p.x, y: b.minY + p.y), proposal: .unspecified) }
    }
    private func place(_ w: CGFloat, _ vs: Subviews) -> (CGSize, [CGPoint]) {
        var x: CGFloat = 0, y: CGFloat = 0, h: CGFloat = 0, right: CGFloat = 0
        var pts: [CGPoint] = []
        for v in vs {
            let s = v.sizeThatFits(.unspecified)
            if x > 0 && x + s.width > w { (x, y, h) = (0, y + h + spacing, 0) }
            pts.append(CGPoint(x: x, y: y))
            (x, h, right) = (x + s.width + spacing, max(h, s.height), max(right, x + s.width))
        }
        return (CGSize(width: right, height: y + h), pts)
    }
}

/// 一条结构化回答：结论 → 内容块 → 操作区 → 风险区。内容块逐个出现，风险区出来之前按钮不能点。
struct AnswerCard: View {
    @Environment(AppModel.self) private var m
    @Environment(\.accessibilityReduceMotion) private var calm
    let id: String
    let a: Answer
    /// 最新的一条回答：回车触发它的主按钮
    let latest: Bool
    @State private var stage: Int
    /// 点了某条风险后，高亮它指向的清理项
    @State private var mark: Set<String> = []
    @State private var openRisk: Set<String> = []
    @State private var more: Set<Int> = []
    @State private var copied = false
    private let fold = 12

    init(id: String, a: Answer, latest: Bool, fresh: Bool) {
        (self.id, self.a, self.latest) = (id, a, latest)
        _stage = State(initialValue: fresh ? 0 : a.lastStage)
    }

    var body: some View {
        let live = m.live, on = a.nowPicked(live), risks = a.risks(picked: on, live: live)
        VStack(alignment: .leading, spacing: 14) {
            Text(rich(a.summary)).font(.title3).lineSpacing(4).textSelection(.enabled).fixedSize(horizontal: false, vertical: true).accessibilityAddTraits(.isHeader)
            ForEach(Array(a.blocks.enumerated()), id: \.offset) { i, b in
                // 逐段淡入只改透明度：卡片一出现就是完整高度，淡入过程中页面不会跳
                block(i, b, on).opacity(stage > i ? 1 : 0).offset(y: stage > i || calm ? 0 : 8).accessibilityHidden(stage <= i)
            }
            Group {
                if a.outdated(live) { outdated }
                if !a.actions.isEmpty { Flow { ForEach(a.actions) { button($0, a.state($0, live), on) } } }
                if !risks.isEmpty { riskArea(risks) }
                footer(on)
            }.opacity(stage >= a.lastStage ? 1 : 0).allowsHitTesting(stage >= a.lastStage).accessibilityHidden(stage < a.lastStage)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .task {
            guard stage < a.lastStage else { return }
            for k in (stage + 1)...a.lastStage {
                if !calm { try? await Task.sleep(for: .milliseconds(150)) }
                withAnimation(calm ? nil : .smooth(duration: 0.3)) { stage = k }
            }
            if m.freshAnswer == id { m.freshAnswer = nil }
        }
    }

    // MARK: 内容块
    @ViewBuilder private func block(_ i: Int, _ b: AnswerBlock, _ on: Set<String>) -> some View {
        switch b.kind {
        case "stats":
            HStack(spacing: 10) {
                ForEach(Array(b.stats.prefix(4).enumerated()), id: \.offset) { _, s in
                    Card { Text(s.label).font(.caption).foregroundStyle(.secondary); Text(s.value).font(.system(size: 22, weight: .bold, design: .rounded)).monospacedDigit().lineLimit(1).minimumScaleFactor(0.6) }
                        .accessibilityElement(children: .combine)
                }
            }
        case "points":
            VStack(alignment: .leading, spacing: 7) {
                ForEach(Array(b.lines.enumerated()), id: \.offset) { _, l in
                    HStack(alignment: .firstTextBaseline, spacing: 8) { Text("•").foregroundStyle(.tertiary); Text(rich(l)).lineSpacing(2).textSelection(.enabled).fixedSize(horizontal: false, vertical: true) }
                }
            }
        case "table":
            let rows = more.contains(i) ? b.rows : Array(b.rows.prefix(fold))
            Card(pad: 0) {
                Grid(alignment: .leading, horizontalSpacing: 18, verticalSpacing: 0) {
                    GridRow { ForEach(Array(b.head.enumerated()), id: \.offset) { _, h in Text(h).font(.caption.weight(.semibold)).foregroundStyle(.secondary).padding(.vertical, 8) } }
                    ForEach(Array(rows.enumerated()), id: \.offset) { _, r in
                        Divider().gridCellUnsizedAxes(.horizontal)
                        GridRow { ForEach(Array(r.enumerated()), id: \.offset) { _, c in Text(rich(c)).font(.callout).monospacedDigit().textSelection(.enabled).fixedSize(horizontal: false, vertical: true).padding(.vertical, 7) } }
                    }
                }.padding(.horizontal, 14)
                rest(i, b.rows.count)
            }
        case "items":
            let ids = more.contains(i) ? b.ids : Array(b.ids.prefix(fold))
            Card(pad: 0) {
                ForEach(Array(ids.enumerated()), id: \.element) { k, x in
                    let it = m.item(x)
                    HStack(spacing: 11) {
                        IconTile(name: it.map { Look.icon($0.category) } ?? "checkmark", color: it.map { Look.cat($0.category) } ?? Look.gray)
                        VStack(alignment: .leading, spacing: 1) {
                            Text(it?.title ?? a.items.first { $0.id == x }?.name ?? "已经清理过的一项").lineLimit(1).truncationMode(.middle).foregroundStyle(it == nil ? .secondary : .primary)
                            Text(it.map { Look.levelName($0.level) + " · " + $0.why } ?? "已经清理过").font(.caption).foregroundStyle(.secondary).lineLimit(1)
                        }
                        Spacer(minLength: 8)
                        if let it { TwoSizes(free: it.free, occ: it.occ, unknown: it.unknownFree); RevealButton(path: it.path) }
                    }
                    .padding(.horizontal, 14).padding(.vertical, 8).background(mark.contains(x) ? AnyShapeStyle(Look.red.opacity(0.1)) : AnyShapeStyle(.clear)).rowDivider(k < ids.count - 1, inset: 53)
                }
                rest(i, b.ids.count)
            }
        case "steps":
            VStack(alignment: .leading, spacing: 9) {
                ForEach(Array(b.steps.enumerated()), id: \.offset) { k, s in
                    HStack(alignment: .firstTextBaseline, spacing: 9) {
                        Text("\(k + 1)").font(.caption.weight(.bold)).monospacedDigit().foregroundStyle(.white).frame(width: 18, height: 18).background(Look.blue, in: .circle)
                        Text(rich(s.text)).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                        // 只是打开页面，不带任何对象，也不执行任何事
                        if let p = Page(rawValue: s.page) { Button("打开\(p.title)") { m.page = p }.controlSize(.small) }
                    }
                }
            }
        case "note": if let l = b.lines.first { Label { Text(rich(l)).fixedSize(horizontal: false, vertical: true) } icon: { Image(systemName: "info.circle") }.font(.callout).foregroundStyle(.secondary) }
        case "plan": if let p = b.plan { PlanCard(p: p, names: Dictionary(a.items.map { ($0.id, $0.name) }, uniquingKeysWith: { x, _ in x }), can: a.togglable, on: on, mark: mark) { x in var v = on; if v.remove(x) == nil { v.insert(x) }; m.update(id) { $0.picked = Array(v).sorted() } } }
        case "guesses": VStack(alignment: .leading, spacing: 10) { ForEach(b.guesses) { GuessCard(g: $0) } }
        default: EmptyView()
        }
    }
    /// 超过 12 行先折起来
    @ViewBuilder private func rest(_ i: Int, _ n: Int) -> some View {
        if n > fold && !more.contains(i) { Button("显示其余 \(n - fold) 项") { withAnimation(.smooth) { _ = more.insert(i) } }.buttonStyle(.link).padding(.horizontal, 14).padding(.vertical, 9) }
    }

    // MARK: 操作区
    private func label(_ x: AnswerAction, _ on: Set<String>) -> String {
        // 默认勾选时用引擎算好的腾出量；勾选改过之后，按钮上的数量跟着变
        guard x.kind == "go_clean" else { return x.label }
        return on == Set(a.defaultPicked).intersection(a.togglable) ? x.label : on.isEmpty ? "去清理" : "去清理这 \(on.count) 项"
    }
    @ViewBuilder private func button(_ x: AnswerAction, _ st: ActState, _ on: Set<String>) -> some View {
        switch st {
        case .done(let t): Label(t, systemImage: "checkmark.circle.fill").foregroundStyle(Look.green).font(.callout).padding(.vertical, 4).accessibilityLabel("已完成：\(t)")
        case .stale(let why): Label("\(label(x, on)) · 已失效", systemImage: "clock.badge.xmark").font(.callout).foregroundStyle(.tertiary).padding(.vertical, 4).help(why).accessibilityLabel("\(label(x, on))，已失效，\(why)")
        default:
            let busy: String? = if case .busy(let w) = st { w } else { nil }
            let main = x.primary && !x.risky && st == .ready, to = Page(rawValue: x.page)?.title ?? "对应的页面"
            let words = HStack(spacing: 5) {
                Text(st == .went ? "已前往，再去\(to)" : label(x, on))
                if x.jump { Image(systemName: "arrow.up.right").font(.caption.weight(.semibold)) }
            }
            let b = Button { m.act(x, in: id) } label: { if x.risky && busy == nil { words.foregroundStyle(Look.red) } else { words } }
                .disabled(busy != nil || !a.canAct(stage: stage)).help(busy ?? (x.jump ? "带你去\(to)，执行要在那里由你确认" : ""))
                // 高风险的按钮不做默认按钮，不响应回车
                .keyboardShortcut(main && latest ? .defaultAction : nil)
            if main { b.buttonStyle(.borderedProminent) } else { b.buttonStyle(.bordered) }
        }
    }
    private var outdated: some View {
        HStack(spacing: 8) {
            Image(systemName: "clock.arrow.circlepath").foregroundStyle(Look.orange)
            Text("这条回答引用的数据已经变了。").foregroundStyle(.secondary)
            if !a.question.isEmpty { Button("按最新数据重新回答") { Task { await m.ask(a.question) } }.disabled(m.thinking || m.scan != nil) }
        }.font(.callout)
    }

    // MARK: 风险区：有风险才出现，红色小字，全部显示
    private func riskArea(_ v: [AnswerRisk]) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            ForEach(Array(v.enumerated()), id: \.element.id) { i, r in
                let ids = Set(r.objs.map(\.id).filter { !$0.isEmpty }), many = r.objs.count > 2
                VStack(alignment: .leading, spacing: 2) {
                    Button {
                        // 点一条风险：高亮它指向的清理项；对象多的展开名单
                        withAnimation(.snappy) { mark = mark == ids ? [] : ids; if many, openRisk.remove(r.id) == nil { openRisk.insert(r.id) } }
                    } label: {
                        HStack(alignment: .firstTextBaseline, spacing: 5) {
                            Image(systemName: "exclamationmark.triangle.fill").font(.system(size: 9.5))
                            Text((i == 0 ? "风险提示　" : "") + r.text + (many ? (openRisk.contains(r.id) ? "　收起" : "　看是哪几个") : "")).multilineTextAlignment(.leading).fixedSize(horizontal: false, vertical: true)
                        }.contentShape(.rect)
                    }.buttonStyle(.plain).allowsHitTesting(!ids.isEmpty || many)
                    if many && openRisk.contains(r.id) { ForEach(Array(Set(r.objs.map(\.name))).sorted(), id: \.self) { Text("· " + $0).padding(.leading, 15) } }
                }
            }
        }
        .font(.system(size: 11)).foregroundStyle(Look.red).textSelection(.enabled)
        .accessibilityElement(children: .contain).accessibilityLabel("风险提示，共 \(v.count) 条")
    }
    private func footer(_ on: Set<String>) -> some View {
        HStack(spacing: 10) {
            Text(a.restored == true ? "\(Fmt.date(a.at)) 的回答" : "\(Fmt.date(a.at)) 生成")
            Button(copied ? "已复制" : "复制") {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(a.plainText(picked: on) { m.item($0)?.title }, forType: .string)
                copied = true
                Task { try? await Task.sleep(for: .seconds(2)); copied = false }
            }.buttonStyle(.link)
        }.font(.caption).foregroundStyle(.tertiary)
    }
}

/// 方案里要清的项。可安全清理的在这里勾选；「需确认」的只列出，到页面上核对后自己勾。
struct PlanCard: View {
    @Environment(AppModel.self) private var m
    let p: Plan
    /// 回答生成时各项的名字：清掉以后还能认出是哪一项
    let names: [String: String]
    let can, on, mark: Set<String>
    let toggle: (String) -> Void
    var body: some View {
        Card(pad: 0) {
            HStack { Label(p.reviewed ? "方案，已复核" : "方案，复核没有完成", systemImage: p.reviewed ? "checkmark.shield.fill" : "exclamationmark.shield").fontWeight(.semibold).foregroundStyle(p.reviewed ? Look.green : Look.orange); Spacer(); Text("已勾选 \(on.count) 项，共 \(p.items.count) 项").monospacedDigit().foregroundStyle(.secondary).contentTransition(.numericText()) }.padding(14).rowDivider()
            ForEach(p.items) { x in
                let it = m.item(x.id), free = it != nil && can.contains(x.id) && it?.block == nil
                Button { toggle(x.id) } label: {
                    HStack(alignment: .top, spacing: 11) {
                        CheckMark(on: on.contains(x.id), locked: !free)
                        VStack(alignment: .leading, spacing: 2) {
                            HStack { Text(it.map(\.title) ?? names[x.id] ?? "已经清理过的一项").lineLimit(1).truncationMode(.middle); if it == nil { Tag("已清理", .secondary) }; Tag(x.verdict, x.verdict == "同意" ? Look.green : x.verdict == "反对" ? Look.red : Look.orange); if it != nil && !can.contains(x.id) { Tag("需确认", Look.orange) } }
                            if !x.reason.isEmpty { Text(x.reason).font(.caption).foregroundStyle(.secondary) }
                            if !x.review.isEmpty { Text("复核：\(x.review)").font(.caption).foregroundStyle(x.verdict == "同意" ? AnyShapeStyle(.secondary) : AnyShapeStyle(Look.orange)) }
                            if it != nil && !can.contains(x.id) { Text("这里不能勾。到「智能清理」页核对后，由你自己勾选。").font(.caption).foregroundStyle(.secondary) }
                        }.multilineTextAlignment(.leading)
                        Spacer()
                        if let it { TwoSizes(free: it.free, occ: it.occ, unknown: it.unknownFree) }
                    }.padding(.horizontal, 14).padding(.vertical, 9).background(mark.contains(x.id) ? AnyShapeStyle(Look.red.opacity(0.1)) : AnyShapeStyle(.clear)).contentShape(.rect)
                }.buttonStyle(.plain).disabled(!free).rowDivider(x.id != p.items.last?.id || !p.overall.isEmpty, inset: 44)
            }
            if !p.overall.isEmpty { Text("复核意见：\(p.overall)").font(.callout).foregroundStyle(.secondary).padding(14) }
        }
    }
}

struct GuessCard: View {
    @Environment(AppModel.self) private var m
    let g: Guess
    @State private var learned: Set<String> = []
    var body: some View {
        Card {
            HStack { Text(Fmt.home(g.path, m.home)).font(.body.monospaced()).lineLimit(1).truncationMode(.middle); Spacer(); Text(Fmt.size(g.size)).monospacedDigit().foregroundStyle(.secondary); RevealButton(path: g.path) }
            HStack { Tag(g.tier, g.tier == "不要删" ? Look.gray : g.tier == "需确认" ? Look.orange : Look.green); Tag(g.category, Look.blue); Tag("把握：\(g.confidence)", g.confidence == "低" ? Look.orange : Look.gray); if g.sensitive { Tag("可能含凭据", Look.red) } }.padding(.vertical, 5)
            Text(g.whatItIs).font(.callout)
            ForEach(g.parts.filter { $0.deletable == "可以" }, id: \.name) { q in
                HStack { Image(systemName: "folder").foregroundStyle(.secondary); Text(q.name).font(.callout.monospaced()); Text(q.guess).font(.caption).foregroundStyle(.secondary); Spacer()
                    // 只写一条「需确认」规则，不动磁盘
                    Button(learned.contains(q.name) ? "已记住" : "记住：这个能清") { Task { if await m.learn(g.path + "/" + q.name, why: q.guess) { learned.insert(q.name) } } }.disabled(learned.contains(q.name)).controlSize(.small)
                }.padding(.top, 6)
            }
        }
    }
}
