import XCTest

@testable import OmegaNotchKit

final class NeedsYouTests: XCTestCase {
  private let now = Date(timeIntervalSince1970: 1_800_000_000)

  private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
    try ServerMessage.decoder.decode(type, from: Data(json.utf8))
  }

  private func request(_ id: String = "r1", whole: Bool = true) throws -> PermissionRequest {
    try decode(
      PermissionRequest.self,
      #"{"id":"\#(id)","provider":"claude_code","session_id":"s1","tool":"Bash","detail":"ls","whole":\#(whole)}"#)
  }

  private func reading(_ provider: String, _ name: String, status: String = "ok") throws -> UsageReading {
    try decode(
      UsageReading.self,
      #"{"provider":"\#(provider)","display_name":"\#(name)","fidelity":"official","status":"\#(status)","windows":[]}"#)
  }

  private func chat(_ provider: String, _ id: String, _ state: String, minutesAgo: Double) throws -> ChatSummary {
    let at = ISO8601DateFormatter().string(from: now.addingTimeInterval(-60 * minutesAgo))
    return try decode(
      ChatSummary.self,
      #"{"provider":"\#(provider)","id":"\#(id)","title":"T \#(id)","state":"\#(state)","live":true,"updated_at":"\#(at)","messages":1}"#)
  }

  func testTheListGoesByLongestWaitAcrossTools() throws {
    let sessions = [
      SessionState(provider: "claude_code", kind: .waitingYou, label: "x", updatedAt: now),
      SessionState(provider: "copilot", kind: .waitingYou, label: nil, updatedAt: now.addingTimeInterval(-1800)),
      SessionState(provider: "codex", kind: .waitingYou, label: nil, updatedAt: now),
    ]
    let readings = [
      try reading("claude_code", "Claude Code"), try reading("cursor", "Cursor"),
      try reading("copilot", "Copilot"), try reading("codex", "Codex", status: "disabled"),
    ]
    let chats = [
      try chat("claude_code", "s1", "waiting_you", minutesAgo: 0),
      try chat("claude_code", "s2", "waiting_you", minutesAgo: 4),
      try chat("claude_code", "s3", "idle", minutesAgo: 90),
      try chat("cursor", "c1", "waiting_you", minutesAgo: 12),
    ]
    let list = { permissions in
      WaitingSession.all(readings: readings, sessions: sessions, chats: chats, permissions: permissions)
    }
    // s1 is the one asking: its request stands for it.
    XCTAssertEqual(list([try request()]).map(\.id), ["copilot:", "cursor:c1", "claude_code:s2"])
    XCTAssertEqual(list([]).map(\.id), ["copilot:", "cursor:c1", "claude_code:s2", "claude_code:s1"])
    let bare = try XCTUnwrap(list([]).first)
    XCTAssertEqual(bare.title, "Copilot")
    XCTAssertEqual(bare.detail, "Waiting in its own window")
    XCTAssertNil(bare.chat)
  }

  func testNothingIsAllowedBeforeItIsReadToTheEnd() throws {
    let first = try request()
    var gate = PermissionGate()
    // On screen, but only just.
    gate.seen(first, atEnd: true)
    XCTAssertFalse(gate.canAllow(first, inView: true))
    XCTAssertFalse(gate.canDeny(first))
    XCTAssertEqual(gate.hint(first, inView: true), "")

    gate.settled = first.id
    XCTAssertTrue(gate.canDeny(first))
    XCTAssertFalse(gate.canAllow(first, inView: true))
    XCTAssertEqual(gate.hint(first, inView: true), "Scroll to the end to allow it.")

    gate.seen(first, atEnd: true)
    // Scrolling back up does not take it away.
    gate.seen(first, atEnd: false)
    XCTAssertTrue(gate.canAllow(first, inView: true))
    XCTAssertFalse(gate.canAllow(first, inView: false))

    // The next request starts over.
    let second = try request("r2")
    XCTAssertFalse(gate.canAllow(second, inView: true))
    XCTAssertFalse(gate.canDeny(second))
  }

  func testACutRequestCanOnlyBeDenied() throws {
    let cut = try request(whole: false)
    var gate = PermissionGate()
    gate.settled = cut.id
    gate.seen(cut, atEnd: true)
    XCTAssertFalse(gate.canAllow(cut, inView: true))
    XCTAssertTrue(gate.canDeny(cut))
  }

  func testAForecastCountsOnlyAheadOfNowAndOfTheReset() throws {
    let forecast = LimitForecast(
      provider: "claude_code", displayName: "Claude Code", label: "Current session",
      runsOutAt: now.addingTimeInterval(3000), resetsAt: now.addingTimeInterval(9000))
    XCTAssertEqual(forecast.runsOut(before: forecast.resetsAt, now: now), forecast.runsOutAt)
    XCTAssertNil(forecast.runsOut(before: now.addingTimeInterval(1800), now: now))
    XCTAssertNil(forecast.runsOut(before: forecast.resetsAt, now: now.addingTimeInterval(3600)))
    XCTAssertNil(forecast.runsOut(before: nil, now: now))
  }

  @MainActor
  func testTheClientKeepsWhatTheEngineSends() throws {
    let client = EngineClient(socketPath: "/nonexistent/omega-notch-test.sock")
    client.apply(.permissionsUpdated(enabled: true, requests: [try request()], error: nil))
    XCTAssertTrue(client.answersPermissions)
    XCTAssertEqual(client.needsYou(from: "claude_code"), 1)
    XCTAssertEqual(client.needsYou(from: "cursor"), 0)
    client.apply(.permissionsUpdated(enabled: false, requests: [], error: "port taken"))
    XCTAssertEqual(client.needsYou, 0)
    XCTAssertEqual(client.permissionsError, "port taken")
  }
}
