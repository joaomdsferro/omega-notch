import OmegaNotchKit
import SwiftUI

/// What a ring means, spelled out: limit windows, today's tokens, and the
/// chats behind them. It stays open while the pointer is on it.
struct CardView: View {
  var client: EngineClient
  var provider: String
  var edge: String
  var s: CGFloat
  var now: Date
  var tailOffset: CGFloat
  var bannerKind: String
  var bannerLabel: String
  /// The chat under the pointer, from the notch's own pointer tracking.
  var hoveredChat = ""
  /// Reports where a chat row sits (nil once it is gone), for that tracking.
  var placeChat: (String, CGRect?) -> Void = { _, _ in }
  /// The card is showing, and fits its panel.
  var active = true
  var inView = true
  /// Says which of the placed keys cannot be clicked yet.
  var blockChat: (String, Bool) -> Void = { _, _ in }

  private var reading: UsageReading? { client.reading(for: provider) }
  private var session: SessionState? { reading == nil ? nil : client.session(for: provider) }
  private var sessionKind: SessionKind { session?.kind ?? .idle }
  private var sessionLabel: String { session?.label ?? "" }
  private var status: String { reading?.status ?? "offline" }
  private var stats: TokenStats? { reading == nil ? nil : client.tokens(for: provider) }
  /// A request to decide on takes the place of the numbers and the chats.
  private var asking: Bool { !client.permissions.isEmpty }
  private var chats: [ChatSummary] { reading == nil ? [] : client.chats(for: provider) }

  var body: some View {
    VStack(alignment: .leading, spacing: 12 * s) {
      if !bannerKind.isEmpty { banner }
      header
      if sessionKind == .busy && !sessionLabel.isEmpty {
        Text(sessionLabel)
          .font(.notch(11.5 * s))
          .foregroundStyle(Theme.textSecondary)
          .lineLimit(1)
          .padding(.top, -6 * s)
      }
      if client.needsYou > 0 {
        NeedsYouView(
          client: client, now: now, s: s, active: active, inView: inView, hovered: hoveredChat,
          place: placeChat, block: blockChat)
        Rectangle().fill(Theme.hairline).frame(height: 1)
      }
      if !message.isEmpty {
        Text(message)
          .font(.notch(11.5 * s))
          .foregroundStyle(status == "error" ? Theme.critical : Theme.textSecondary)
          .lineSpacing(2 * s)
          .fixedSize(horizontal: false, vertical: true)
      }
      ForEach(Array((reading?.windows ?? []).enumerated()), id: \.offset) { _, window in
        UsageRow(
          window: window,
          forecast: status == "ok"
            ? client.forecasts(for: provider).first { $0.label == window.label } : nil,
          now: now, s: s)
      }
      if let stats, !asking {
        Rectangle().fill(Theme.hairline).frame(height: 1)
        TokenPanel(stats: stats, s: s)
      }
      // Finished chats to read come first, under their own heading.
      let unread = chats.filter(\.isUnread)
      let rest = chats.filter { !$0.isUnread }.prefix(max(2, 5 - unread.count))
      if !unread.isEmpty {
        Rectangle().fill(Theme.hairline).frame(height: 1)
        // Every one to read, also those past the five shown; no pill while
        // the engine is offline, as the click could do nothing.
        chatSection(
          "TO READ · \(unread.count)", color: Theme.unread, chats: Array(unread.prefix(5)),
          markAllRead: client.connected ? { client.markRead(unread) } : nil
        )
      }
      if !rest.isEmpty {
        Rectangle().fill(Theme.hairline).frame(height: 1)
        chatSection("RECENT CHATS", color: Theme.textSecondary, chats: Array(rest))
      }
    }
    .padding(16 * s)
    .frame(width: 320 * s, alignment: .topLeading)
    .background {
      RoundedRectangle(cornerRadius: 20 * s)
        .fill(Theme.card)
        .overlay(RoundedRectangle(cornerRadius: 20 * s).strokeBorder(Theme.cardStroke, lineWidth: 1))
        .shadow(color: .black.opacity(0.6), radius: 18, y: 8)
    }
    .overlay {
      CardTail(edge: edge, offset: tailOffset, half: 10 * s, length: 11 * s).fill(Theme.card)
    }
  }

  /// `markAllRead`, when given, puts a "Mark all read" action on the heading.
  private func chatSection(
    _ heading: String, color: Color, chats: [ChatSummary], markAllRead: (() -> Void)? = nil
  ) -> some View {
    VStack(alignment: .leading, spacing: 9 * s) {
      HStack(alignment: .center) {
        Text(heading)
          .font(.notch(10.5 * s, .semibold))
          .kerning(0.6)
          .foregroundStyle(color)
        if let markAllRead {
          Spacer(minLength: 8 * s)
          markAllReadButton(action: markAllRead)
        }
      }
      ForEach(chats) { chat in
        ChatRow(chat: chat, now: now, s: s, hovered: hoveredChat == chat.id) { client.openChat(chat) }
          .onGeometryChange(for: CGRect.self, of: { $0.frame(in: .named(NotchView.space)) }) {
            placeChat(chat.id, $0)
          }
          .onDisappear { placeChat(chat.id, nil) }
      }
    }
  }

  /// The pointer key for the "Mark all read" button in the card's own
  /// pointer tracking; `#` never starts a chat id.
  static let markAllReadKey = "#mark-all-read"

  /// A pill in the unread colour that fills in under the pointer, so it reads
  /// as something to click. Hover comes from the notch's pointer tracking, as
  /// the chat rows' does.
  private func markAllReadButton(action: @escaping () -> Void) -> some View {
    let hovered = hoveredChat == Self.markAllReadKey
    return HStack(spacing: 4 * s) {
      Image(systemName: "checkmark")
        .font(.system(size: 8.5 * s, weight: .bold))
      Text("Mark all read")
        .font(.notch(10.5 * s, .semibold))
    }
    .foregroundStyle(hovered ? Theme.text : Theme.unread)
    .padding(.horizontal, 8 * s)
    .padding(.vertical, 3.5 * s)
    .background(Capsule().fill(Theme.unread.opacity(hovered ? 0.32 : 0.14)))
    .overlay(Capsule().strokeBorder(Theme.unread.opacity(hovered ? 0.7 : 0.35), lineWidth: 1))
    .animation(.easeOut(duration: 0.12), value: hovered)
    .contentShape(Capsule())
    .onTapGesture(perform: action)
    .onGeometryChange(for: CGRect.self, of: { $0.frame(in: .named(NotchView.space)) }) {
      placeChat(Self.markAllReadKey, $0)
    }
    .onDisappear { placeChat(Self.markAllReadKey, nil) }
    .accessibilityElement(children: .ignore)
    .accessibilityAddTraits(.isButton)
    .accessibilityLabel("Mark all chats to read as read")
    .accessibilityAction(.default, action)
  }

  private var message: String {
    guard let reading else {
      return client.connected
        ? "No providers are switched on. Open Settings to pick some."
        : "Engine offline — waiting for omega-notch-engine."
    }
    return reading.message ?? ""
  }

  /// Peek: why the card opened on its own.
  private var banner: some View {
    let (tint, title): (Color, String) =
      switch bannerKind {
      case "waiting_you": (Theme.waiting, "Needs you")
      case "limit": (Theme.watch, "")
      case "limit_reached": (Theme.critical, "")
      case "limit_back": (Theme.ample, "")
      default: (Theme.ample, "Finished")
      }
    // A limit's label already says it all.
    let text = [title, bannerLabel].filter { !$0.isEmpty }.joined(separator: "  ·  ")
    return Text(text)
      .font(.notch(12 * s, .semibold))
      .foregroundStyle(tint)
      .lineLimit(1)
      .padding(.horizontal, 10 * s)
      .padding(.vertical, 6 * s)
      .frame(maxWidth: .infinity, alignment: .leading)
      .background(RoundedRectangle(cornerRadius: 9 * s).fill(tint.opacity(0.14)))
  }

  private var header: some View {
    HStack(alignment: .firstTextBaseline, spacing: 9 * s) {
      ProviderLogo(
        provider: reading?.provider ?? "", style: client.config.logoStyle(reading?.provider ?? ""),
        size: 18 * s, color: Theme.text, inline: true
      )
        .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 5 * s }
      Text(reading?.displayName ?? "Omega Notch")
        .font(.notch(14.5 * s, .semibold))
        .foregroundStyle(Theme.text)
        .lineLimit(1)
      Spacer(minLength: 8 * s)
      Text(stateText)
        .font(.notch(11.5 * s, sessionKind == .idle ? .regular : .semibold))
        .foregroundStyle(
          sessionKind == .waitingYou
            ? Theme.waiting : sessionKind == .busy ? Theme.text : Theme.textSecondary)
    }
  }

  private var stateText: String {
    switch sessionKind {
    case .busy: return "Working"
    case .waitingYou: return "Needs you"
    case .idle:
      guard let reading else { return "" }
      if reading.fidelity == "derived" { return "Estimated" }
      if reading.fetchedAt != nil && (status == "ok" || status == "stale") {
        return "Updated " + Format.ago(reading.fetchedAt, now: now)
      }
      return ""
    }
  }
}

/// One limit window: what it is, when it resets, and how much is gone.
struct UsageRow: View {
  var window: UsageWindow
  /// Set when the recent pace empties it before the reset.
  var forecast: LimitForecast?
  var now: Date
  var s: CGFloat

  var body: some View {
    let pct = max(0, min(100, window.usedPct))
    VStack(alignment: .leading, spacing: 6 * s) {
      HStack(alignment: .firstTextBaseline) {
        Text(window.label.isEmpty ? "Usage" : window.label)
          .font(.notch(12.5 * s))
          .foregroundStyle(Theme.text)
          .lineLimit(1)
        Spacer(minLength: 8 * s)
        Text(Format.resetsIn(window.resetsAt, now: now))
          .font(.notch(11.5 * s))
          .foregroundStyle(Theme.textSecondary)
      }
      GeometryReader { geo in
        ZStack(alignment: .leading) {
          Capsule().fill(Theme.track)
          Capsule()
            .fill(Theme.usageColor(pct))
            .frame(width: max(pct > 0 ? 4 * s : 0, geo.size.width * pct / 100))
            .animation(.easeOut(duration: 0.4), value: pct)
        }
      }
      .frame(height: 4 * s)
      HStack(alignment: .firstTextBaseline) {
        Text("\(Int(pct.rounded()))% used")
          .foregroundStyle(Theme.textSecondary)
        Spacer(minLength: 8 * s)
        if let at = forecast?.runsOut(before: window.resetsAt, now: now) {
          Text("At this pace, out ~\(Format.formatted(at, "HH:mm"))")
            .foregroundStyle(Theme.watch)
            .lineLimit(1)
        }
      }
      .font(.notch(11 * s, tabular: true))
    }
  }
}

/// Tokens the provider burned today, with the last seven days for scale.
struct TokenPanel: View {
  var stats: TokenStats
  var s: CGFloat

  var body: some View {
    let days = stats.daily
    let peak = max(1, days.map(\.shown).max() ?? 1)
    VStack(alignment: .leading, spacing: 6 * s) {
      HStack(alignment: .firstTextBaseline) {
        Text("TOKENS TODAY")
          .font(.notch(10.5 * s, .semibold))
          .kerning(0.6)
          .foregroundStyle(Theme.textSecondary)
        Spacer()
        Text(Format.tokens(stats.week.fresh) + " this week")
          .font(.notch(11 * s, tabular: true))
          .foregroundStyle(Theme.textSecondary)
      }
      HStack(alignment: .center) {
        Text(Format.tokens(stats.today.fresh))
          .font(.notch(24 * s, .semibold, tabular: true))
          .foregroundStyle(Theme.text)
        Spacer()
        // Seven days, oldest first; today is the bright bar on the right.
        HStack(alignment: .bottom, spacing: 4 * s) {
          ForEach(Array(days.enumerated()), id: \.offset) { index, day in
            RoundedRectangle(cornerRadius: 2 * s)
              .fill(index == days.count - 1 ? Theme.text : Theme.track)
              .frame(width: 8 * s, height: max(2 * s, 30 * s * day.shown / peak))
          }
        }
        .frame(height: 30 * s, alignment: .bottom)
      }
      .frame(height: 30 * s)
      Text(
        "in \(Format.tokens(stats.today.input))  ·  out \(Format.tokens(stats.today.output))  ·  cache write \(Format.tokens(stats.today.cacheWrite))"
      )
      .font(.notch(11 * s, tabular: true))
      .foregroundStyle(Theme.textSecondary)
      .lineLimit(1)
      // Cache re-reads, apart: large but billed at a fraction of input.
      if stats.today.cacheRead > 0 {
        Text("+ \(Format.tokens(stats.today.cacheRead)) re-read from cache, billed at a discount")
          .font(.notch(11 * s, tabular: true))
          .foregroundStyle(Theme.textTertiary)
          .lineLimit(1)
      }
      // Model mix as shares of the headline, only when there is a mix to show.
      let sum = stats.modelsToday.reduce(0) { $0 + $1.shown }
      let models = stats.modelsToday.count < 2 || sum <= 0 ? [] : stats.modelsToday.prefix(3).map {
        "\($0.model) \(Int((100 * $0.shown / sum).rounded()))%"
      }
      if !models.isEmpty {
        Text(models.joined(separator: "  ·  "))
          .font(.notch(11 * s, tabular: true))
          .foregroundStyle(Theme.textTertiary)
          .lineLimit(1)
      }
    }
  }
}

/// One recent chat: is it alive, what is it, where, and what it has cost.
/// Click to jump to it: its window, or a new one resuming it.
struct ChatRow: View {
  var chat: ChatSummary
  var now: Date
  var s: CGFloat
  var hovered: Bool
  var open: () -> Void

  var body: some View {
    VStack(alignment: .leading, spacing: 2 * s) {
      HStack(alignment: .firstTextBaseline, spacing: 9 * s) {
        mark
          .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 4 * s }
        Text(chat.title)
          .font(.notch(12.5 * s, chat.isUnread ? .semibold : .regular))
          .foregroundStyle(Theme.text)
          .lineLimit(1)
        Spacer(minLength: 8 * s)
        Text(when)
          .font(.notch(11 * s, tabular: true))
          .foregroundStyle(
            chat.isUnread
              ? Theme.unread
              : chat.state == .waitingYou
                ? Theme.waiting : chat.state == .busy ? Theme.text : Theme.textSecondary)
      }
      Text(detail)
        .font(.notch(11 * s, tabular: true))
        .foregroundStyle(Theme.textSecondary)
        .lineLimit(1)
        .padding(.leading, 25 * s)
    }
    .padding(4 * s)
    .background(RoundedRectangle(cornerRadius: 6 * s).fill(hovered ? Theme.panelHover : .clear))
    .padding(-4 * s)
    .contentShape(Rectangle())
    .onTapGesture(perform: open)
  }

  /// The mark column: the bot's drawn avatar when the roster styled one, a
  /// plain dot otherwise. The live state rides the avatar's corner, so the
  /// signal survives the drawing.
  private var mark: some View {
    ZStack(alignment: .topTrailing) {
      if let shape = chat.avatarShape, !shape.isEmpty {
        BotAvatar(shape: shape, colorName: chat.avatarColor ?? "")
          .frame(width: 16 * s, height: 16 * s)
        if chat.state != .idle || chat.isUnread {
          Circle()
            .fill(chat.isUnread ? Theme.unread : Theme.stateColor(chat.state))
            .frame(width: 7 * s, height: 7 * s)
            .offset(x: 2 * s, y: -2 * s)
            .breathing(chat.state != .idle)
        }
      } else {
        Circle()
          .fill(chat.isUnread ? Theme.unread : Theme.stateColor(chat.state))
          .frame(width: 7 * s, height: 7 * s)
          .breathing(chat.state != .idle)
          .frame(width: 16 * s, height: 16 * s)
      }
    }
    .frame(width: 16 * s, height: 16 * s)
  }

  /// The folder, model and spend when the tool records them; what the chat
  /// last said when it does not (Grok Bot's bots).
  private var detail: String {
    let parts = Format.chatDetail(chat)
    return parts.isEmpty ? (chat.preview ?? "") : parts
  }

  private var when: String {
    switch chat.state {
    case .busy: "working"
    case .waitingYou: "needs you"
    case .idle:
      chat.isUnread
        ? "finished " + Format.ago(chat.updatedAt, now: now) : Format.ago(chat.updatedAt, now: now)
    }
  }
}
