import OmegaNotchKit
import SwiftUI

/// Everything waiting for you, from every tool, in whichever card is open:
/// permission requests first, then the sessions stopped the longest.
struct NeedsYouView: View {
  var client: EngineClient
  var now: Date
  var s: CGFloat
  /// The card is showing, and fits its window.
  var active: Bool
  var inView: Bool
  var hovered: String
  var place: (String, CGRect?) -> Void
  var block: (String, Bool) -> Void

  private var permissions: [PermissionRequest] { client.permissions }
  private var waiting: [WaitingSession] { client.waitingSessions }
  private var maxRows: Int { permissions.isEmpty ? 4 : 2 }

  var body: some View {
    VStack(alignment: .leading, spacing: 9 * s) {
      Text(verbatim: "NEEDS YOU · \(permissions.count + waiting.count)")
        .font(.notch(10.5 * s, .semibold))
        .kerning(0.6)
        .foregroundStyle(Theme.waiting)
      if let request = permissions.first {
        PermissionPanel(
          request: request, count: permissions.count, s: s, active: active, inView: inView,
          hovered: hovered, place: place, block: block
        ) { allow, always in
          client.answerPermission(request, allow: allow, always: always)
        }
      }
      ForEach(waiting.prefix(maxRows)) { row($0) }
      if waiting.count > maxRows {
        Text(verbatim: "+\(waiting.count - maxRows) more")
          .font(.notch(11 * s))
          .foregroundStyle(Theme.textSecondary)
      }
    }
  }

  @ViewBuilder private func row(_ session: WaitingSession) -> some View {
    let key = "#wait-\(session.id)"
    let open = { if let chat = session.chat { client.openChat(chat) } }
    let content = VStack(alignment: .leading, spacing: 2 * s) {
      HStack(alignment: .firstTextBaseline, spacing: 9 * s) {
        ProviderGlyph(provider: session.provider, color: Theme.text)
          .frame(width: 16 * s, height: 16 * s)
          .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 4 * s }
        Text(verbatim: session.title)
          .font(.notch(12.5 * s, .semibold))
          .foregroundStyle(Theme.text)
          .lineLimit(1)
        Spacer(minLength: 8 * s)
        Text(Format.ago(session.since, now: now))
          .font(.notch(11 * s, tabular: true))
          .foregroundStyle(Theme.waiting)
      }
      Text(verbatim: session.detail)
        .font(.notch(11 * s))
        .foregroundStyle(Theme.textSecondary)
        .lineLimit(1)
        .padding(.leading, 25 * s)
    }
    .padding(4 * s)
    .background(RoundedRectangle(cornerRadius: 6 * s).fill(hovered == key ? Theme.panelHover : .clear))
    .padding(-4 * s)

    if session.chat != nil {
      content
        .contentShape(Rectangle())
        .onTapGesture(perform: open)
        .onGeometryChange(for: CGRect.self, of: { $0.frame(in: .named(NotchView.space)) }) { place(key, $0) }
        .onDisappear { place(key, nil) }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isButton)
        .accessibilityAction(.default, open)
    } else {
      content.accessibilityElement(children: .combine)
    }
  }
}

/// What a session asks leave to do. The same prompt is open in the terminal;
/// whichever is answered first counts.
struct PermissionPanel: View {
  var request: PermissionRequest
  var count: Int
  var s: CGFloat
  var active: Bool
  var inView: Bool
  var hovered: String
  var place: (String, CGRect?) -> Void
  var block: (String, Bool) -> Void
  var answer: (_ allow: Bool, _ always: Bool) -> Void

  @State private var gate = PermissionGate()
  /// The text's height, and where its end is in the box that scrolls it.
  @State private var textHeight: CGFloat = 0
  @State private var textEnd: CGFloat = .infinity

  private static let box = "permission-detail"
  private var boxHeight: CGFloat { min(textHeight, 150 * s) }
  private var atEnd: Bool { textHeight > 0 && textEnd <= boxHeight + 2 }
  /// Starts over for each request, and each time the card opens.
  private var turn: String { active ? request.id : "" }

  var body: some View {
    let canAllow = gate.canAllow(request, inView: inView)
    let hint = gate.hint(request, inView: inView)
    VStack(alignment: .leading, spacing: 8 * s) {
      HStack(alignment: .firstTextBaseline) {
        Text(verbatim: "Allow \(request.tool)" + (request.project.map { " in \($0)" } ?? "") + "?")
          .font(.notch(12.5 * s, .semibold))
          .foregroundStyle(Theme.waiting)
          .lineLimit(1)
        Spacer(minLength: 8 * s)
        if count > 1 {
          Text(verbatim: "1 of \(count)").font(.notch(11 * s)).foregroundStyle(Theme.textSecondary)
        }
      }
      if let description = request.description, !description.isEmpty {
        note(description, size: 11.5)
      }
      detail
      if !hint.isEmpty { note(hint) }
      if request.whole, let always = request.always { note("Always allows \(always).") }
      HStack(spacing: 8 * s) {
        Spacer(minLength: 0)
        choice("Deny", key: "#deny", ready: gate.canDeny(request)) { answer(false, false) }
        if request.whole, request.always != nil {
          choice("Always allow", key: "#always", ready: canAllow) { answer(true, true) }
        }
        choice("Allow", key: "#allow", primary: true, ready: canAllow) { answer(true, false) }
      }
    }
    .task(id: turn) {
      gate.reset()
      guard !turn.isEmpty else { return }
      try? await Task.sleep(for: .milliseconds(700))
      guard !Task.isCancelled else { return }
      gate.settled = request.id
      gate.seen(request, atEnd: atEnd)
    }
    .onChange(of: atEnd) { gate.seen(request, atEnd: atEnd) }
  }

  private func note(_ text: String, size: CGFloat = 11) -> some View {
    Text(verbatim: text)
      .font(.notch(size * s))
      .foregroundStyle(Theme.textSecondary)
      .fixedSize(horizontal: false, vertical: true)
  }

  private var detail: some View {
    ScrollView(.vertical) {
      Text(verbatim: request.detail)
        .font(.system(size: 11 * s, design: .monospaced))
        .foregroundStyle(Theme.text)
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: .infinity, alignment: .leading)
        .onGeometryChange(for: CGRect.self, of: { $0.frame(in: .named(Self.box)) }) {
          textHeight = $0.height
          textEnd = $0.maxY
        }
    }
    .coordinateSpace(.named(Self.box))
    // Each request, and each opening, starts at the top.
    .id(turn)
    .frame(height: max(1, boxHeight))
    .padding(8 * s)
    .background(RoundedRectangle(cornerRadius: 8 * s).fill(Theme.track))
  }

  private func choice(
    _ label: String, key: String, primary: Bool = false, ready: Bool, action: @escaping () -> Void
  ) -> some View {
    let lit = ready && hovered == key
    let act = { if ready { action() } }
    return Text(verbatim: label)
      .font(.notch(12 * s, .semibold))
      .foregroundStyle(primary ? Color.black : Theme.text)
      .lineLimit(1)
      .fixedSize()
      .padding(.horizontal, 14 * s)
      .frame(minWidth: 76 * s, minHeight: 30 * s)
      .background {
        let shape = RoundedRectangle(cornerRadius: 9 * s)
        shape.fill(primary ? Theme.ample : Theme.track)
          .overlay(shape.fill(Color.white.opacity(lit ? 0.14 : 0)))
      }
      .opacity(ready ? 1 : 0.45)
      .animation(.easeOut(duration: 0.12), value: lit)
      .animation(.easeOut(duration: 0.12), value: ready)
      .contentShape(Rectangle())
      .onTapGesture(perform: act)
      .onGeometryChange(for: CGRect.self, of: { $0.frame(in: .named(NotchView.space)) }) { place(key, $0) }
      .onChange(of: ready, initial: true) { block(key, !ready) }
      .onDisappear { place(key, nil) }
      .accessibilityElement(children: .ignore)
      .accessibilityLabel("\(label) \(request.tool)")
      .accessibilityAddTraits(.isButton)
      .accessibilityAction(.default, act)
      .disabled(!ready)
  }
}
