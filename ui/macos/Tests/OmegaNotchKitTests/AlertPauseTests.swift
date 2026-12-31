import XCTest

@testable import OmegaNotchKit

final class AlertPauseTests: XCTestCase {
  private let now = Date(timeIntervalSince1970: 1_800_000_000)

  private func config(_ json: String) throws -> NotchConfig {
    NotchConfig(raw: try JSONDecoder().decode(JSONValue.self, from: Data(json.utf8)))
  }

  func testAPauseSilencesAlertsUntilItEnds() throws {
    var c = try config(#"{"alerts":{"enabled":true,"sound":true}}"#)
    XCTAssertTrue(c.announces(at: now))
    c.alertsPausedUntil = now.addingTimeInterval(3600)
    XCTAssertFalse(c.announces(at: now))
    XCTAssertTrue(c.announces(at: now.addingTimeInterval(3601)))
    XCTAssertTrue(c.alertsEnabled)
    c.alertsPausedUntil = nil
    XCTAssertTrue(c.announces(at: now))
  }

  func testMorningIsTheNextEight() throws {
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = try XCTUnwrap(TimeZone(identifier: "UTC"))
    let at = { (day: Int, hour: Int) in
      calendar.date(from: DateComponents(year: 2027, month: 1, day: day, hour: hour))!
    }
    XCTAssertEqual(NotchConfig.morning(after: at(1, 23), calendar: calendar), at(2, 8))
    XCTAssertEqual(NotchConfig.morning(after: at(2, 1), calendar: calendar), at(2, 8))
  }

  func testALimitThatIsBackOpensWithTheOtherLimits() throws {
    let c = try config(#"{"alerts":{"open_notch_split":true,"open_notch_limits":false}}"#)
    XCTAssertFalse(c.opensNotch(for: "limit_back"))
    XCTAssertTrue(c.opensNotch(for: "finished"))
  }
}
