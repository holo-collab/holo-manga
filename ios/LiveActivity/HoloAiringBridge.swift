import Foundation
import UserNotifications
import ActivityKit
import HoloAiringShared

private struct AiringAlertPayload: Decodable {
    let manga_id: Int64?
    let anilist_id: Int64
    let title: String
    let episode: Int
    let airing_at: Int64
    let lead_mins: Int
}

@_cdecl("hla_sync_airing")
public func hla_sync_airing(_ jsonPtr: UnsafePointer<CChar>?) {
    guard let jsonPtr else { return }
    let raw = String(cString: jsonPtr)
    guard let data = raw.data(using: .utf8),
          let alerts = try? JSONDecoder().decode([AiringAlertPayload].self, from: data) else {
        NSLog("[HoloAiring] failed to decode alerts payload")
        return
    }

    let now = Date()
    let center = UNUserNotificationCenter.current()

    // 1. Replace pending local UNCalendarNotificationTrigger reminders so closed-app users still get notified.
    center.getPendingNotificationRequests { reqs in
        let oldIds = reqs.map(\.identifier).filter { $0.hasPrefix("airing-") }
        if !oldIds.isEmpty {
            center.removePendingNotificationRequests(withIdentifiers: oldIds)
        }
        for a in alerts.prefix(8) {
            let lead = max(1, a.lead_mins)
            let fireDate = Date(timeIntervalSince1970: TimeInterval(a.airing_at - Int64(lead * 60)))
            guard fireDate > now else { continue }
            let content = UNMutableNotificationContent()
            content.title = a.title
            content.body = "Episode \(a.episode) airs in \(lead) min"
            content.sound = .default
            let comps = Calendar.current.dateComponents([.year, .month, .day, .hour, .minute, .second], from: fireDate)
            let trigger = UNCalendarNotificationTrigger(dateMatching: comps, repeats: false)
            let req = UNNotificationRequest(identifier: "airing-\(a.anilist_id)-\(a.episode)", content: content, trigger: trigger)
            center.add(req) { err in
                if let err {
                    NSLog("[HoloAiring] local reminder failed (%@ ep %d): %@", a.title, a.episode, err.localizedDescription)
                }
            }
        }
    }

    // 2. Sync foreground-started ActivityKit Live Activities (Dynamic Island + Lock Screen).
    if #available(iOS 16.1, *) {
        let info = ActivityAuthorizationInfo()
        guard info.areActivitiesEnabled else {
            NSLog("[HoloAiring] Live Activities disabled in Settings")
            return
        }

        let activeTargets = alerts.filter { a in
            let lead = max(1, a.lead_mins)
            let start = TimeInterval(a.airing_at - Int64(lead * 60))
            let end = TimeInterval(a.airing_at + 15 * 60)
            let ts = now.timeIntervalSince1970
            return ts >= start && ts <= end
        }
        let wanted = Array(activeTargets.prefix(2))
        let wantedKeys = Set(wanted.map { "\($0.anilist_id)-\($0.episode)" })

        // End stale activities no longer in the opted-in active window.
        for act in Activity<HoloAiringAttributes>.activities {
            let key = "\(act.attributes.anilistId)-\(act.contentState.episode)"
            if !wantedKeys.contains(key) {
                Task {
                    if #available(iOS 16.2, *) {
                        await act.end(nil, dismissalPolicy: .immediate)
                    } else {
                        await act.end(dismissalPolicy: .immediate)
                    }
                    NSLog("[HoloAiring] ended stale activity %@", key)
                }
            }
        }

        for a in wanted {
            let airingDate = Date(timeIntervalSince1970: TimeInterval(a.airing_at))
            let staleDate = airingDate.addingTimeInterval(15 * 60)
            let status = airingDate > now ? "Airing soon" : "Airing now"
            let state = HoloAiringAttributes.ContentState(airingDate: airingDate, episode: a.episode, statusText: status)
            let key = "\(a.anilist_id)-\(a.episode)"
            if let existing = Activity<HoloAiringAttributes>.activities.first(where: {
                "\($0.attributes.anilistId)-\($0.contentState.episode)" == key
            }) {
                Task {
                    if #available(iOS 16.2, *) {
                        await existing.update(ActivityContent(state: state, staleDate: staleDate))
                    } else {
                        await existing.update(using: state)
                    }
                    NSLog("[HoloAiring] updated activity %@ (%@)", key, a.title)
                }
                continue
            }

            let attrs = HoloAiringAttributes(anilistId: a.anilist_id, title: a.title)
            do {
                let act: Activity<HoloAiringAttributes>
                if #available(iOS 16.2, *) {
                    act = try Activity.request(
                        attributes: attrs,
                        content: ActivityContent(state: state, staleDate: staleDate),
                        pushType: nil
                    )
                } else {
                    act = try Activity.request(
                        attributes: attrs,
                        contentState: state,
                        pushType: nil
                    )
                }
                NSLog("[HoloAiring] Activity started id=%@ key=%@ title=%@ ep=%d", act.id, key, a.title, a.episode)
            } catch {
                NSLog("[HoloAiring] Activity.request FAILED (%@): %@", key, error.localizedDescription)
            }
        }
    }
}
