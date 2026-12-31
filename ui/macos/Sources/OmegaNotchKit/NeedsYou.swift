import Foundation

/// Something a Claude Code session asks leave to do (v6).
public struct PermissionRequest: Codable, Equatable, Sendable, Identifiable {
  public var id: String
  public var provider: String
  public var sessionId: String
  public var project: String?
  public var tool: String
  /// What Claude says it is for.
  public var description: String?
  /// The command, the edit, or the tool's input; plain text.
  public var detail: String
  /// `detail` is all of it. When it is not, it can only be denied here.
  public var whole: Bool
  /// The rule "Always allow" would keep, in words, when there is one.
  public var always: String?
  public var requestedAt: Date?
}

/// An estimate: at its recent pace, a limit runs out before it resets (v6).
public struct LimitForecast: Codable, Equatable, Sendable {
  public var provider: String
  public var displayName: String
  /// The window's own name, such as "Current session".
  public var label: String
  public var runsOutAt: Date
  public var resetsAt: Date

  /// When this window runs out, if that is still ahead and before its reset,
  /// which may have moved since the forecast came.
  public func runsOut(before reset: Date?, now: Date) -> Date? {
    guard let reset, runsOutAt > now, runsOutAt < reset else { return nil }
    return runsOutAt
  }
}

/// A session stopped for you: its chat, or only the tool when it does not
/// say which one waits.
public struct WaitingSession: Equatable, Sendable, Identifiable {
  public var provider: String
  public var tool: String
  public var chat: ChatSummary?
  public var label: String
  public var since: Date?

  public var id: String { "\(provider):\(chat?.id ?? "")" }

  public var title: String {
    if let title = chat?.title, !title.isEmpty { return title }
    return label.isEmpty ? tool : label
  }
  public var detail: String {
    let first = title == tool ? "Waiting in its own window" : tool
    return [first, chat?.project, chat?.surface].compactMap { $0 }.filter { !$0.isEmpty }
      .joined(separator: "  ·  ")
  }

  /// Every session stopped for you, the longest wait first. One with a
  /// permission request is left out: the request itself is shown.
  public static func all(
    readings: [UsageReading], sessions: [SessionState], chats: [ChatSummary], permissions: [PermissionRequest]
  ) -> [WaitingSession] {
    let asked = Set(permissions.map(\.sessionId))
    var out: [WaitingSession] = []
    for reading in readings where reading.status != "disabled" {
      let provider = reading.provider
      let stopped = chats.filter { $0.provider == provider && $0.state == .waitingYou }
      for chat in stopped where !asked.contains(chat.id) {
        out.append(
          WaitingSession(
            provider: provider, tool: reading.displayName, chat: chat, label: "", since: chat.updatedAt))
      }
      if stopped.isEmpty, let session = sessions.first(where: { $0.provider == provider }),
        session.kind == .waitingYou, !permissions.contains(where: { $0.provider == provider })
      {
        out.append(
          WaitingSession(
            provider: provider, tool: reading.displayName, chat: nil, label: session.label ?? "",
            since: session.updatedAt))
      }
    }
    return out.sorted { ($0.since ?? .distantPast) < ($1.since ?? .distantPast) }
  }
}

/// Whether the buttons under a request may be clicked. Nothing is allowed
/// that was not on screen in full, and a request that just slid under the
/// pointer is not answered by accident.
public struct PermissionGate: Equatable, Sendable {
  /// The request that has been on screen for a moment.
  public var settled = ""
  /// The request whose end has been on screen.
  public private(set) var read = ""

  public init() {}

  public mutating func reset() { self = PermissionGate() }

  /// The end of `request`'s text is on screen now, or is not.
  public mutating func seen(_ request: PermissionRequest, atEnd: Bool) {
    if atEnd && settled == request.id { read = request.id }
  }

  public func canDeny(_ request: PermissionRequest) -> Bool { settled == request.id }

  /// `inView`: the card fits its window, so none of it is cut off.
  public func canAllow(_ request: PermissionRequest, inView: Bool) -> Bool {
    inView && request.whole && settled == request.id && read == request.id
  }

  /// Why "Allow" is off, once that is not only for a moment.
  public func hint(_ request: PermissionRequest, inView: Bool) -> String {
    if !inView { return "No room to show it whole here. Allow it in the terminal." }
    if !request.whole { return "Too long to show whole here. Allow it in the terminal." }
    return settled == request.id && read != request.id ? "Scroll to the end to allow it." : ""
  }
}
