import SwiftUI
import WidgetKit
import ActivityKit
import HoloAiringShared

@available(iOS 16.1, *)
private struct HoloAiringTimerView: View {
    let airingDate: Date
    let compact: Bool

    var body: some View {
        let now = Date()
        if airingDate > now {
            Text(timerInterval: now...airingDate, countsDown: true)
                .monospacedDigit()
                .font(compact ? .caption2.weight(.semibold) : .headline.weight(.semibold))
                .foregroundColor(.cyan)
                .frame(maxWidth: compact ? 54 : nil, alignment: .trailing)
        } else {
            Text(compact ? "Live" : "Airing now")
                .font(compact ? .caption2.weight(.semibold) : .subheadline.weight(.semibold))
                .foregroundColor(.cyan)
        }
    }
}

@available(iOS 16.1, *)
struct HoloAiringLiveActivity: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: HoloAiringAttributes.self) { context in
            HStack(spacing: 12) {
                Image(systemName: "bell.fill")
                    .font(.title3)
                    .foregroundColor(.cyan)
                    .frame(width: 32, height: 32)
                    .background(Color.cyan.opacity(0.18))
                    .clipShape(Circle())
                VStack(alignment: .leading, spacing: 2) {
                    Text(context.attributes.title)
                        .font(.subheadline.weight(.semibold))
                        .foregroundColor(.primary)
                        .lineLimit(1)
                    Text("Episode \(context.state.episode) · \(context.state.statusText)")
                        .font(.caption)
                        .foregroundColor(.secondary)
                }
                Spacer(minLength: 8)
                HoloAiringTimerView(airingDate: context.state.airingDate, compact: false)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
            .activityBackgroundTint(Color.black.opacity(0.88))
            .activitySystemActionForegroundColor(.cyan)
        } dynamicIsland: { context in
            DynamicIsland {
                DynamicIslandExpandedRegion(.leading) {
                    HStack(spacing: 4) {
                        Image(systemName: "bell.fill")
                            .foregroundColor(.cyan)
                        Text("Ep \(context.state.episode)")
                            .font(.caption.weight(.semibold))
                            .foregroundColor(.cyan)
                    }
                    .padding(.leading, 4)
                }
                DynamicIslandExpandedRegion(.trailing) {
                    HoloAiringTimerView(airingDate: context.state.airingDate, compact: false)
                        .padding(.trailing, 4)
                }
                DynamicIslandExpandedRegion(.bottom) {
                    HStack {
                        Text(context.attributes.title)
                            .font(.subheadline.weight(.semibold))
                            .lineLimit(1)
                        Spacer()
                        Text(context.state.statusText)
                            .font(.caption2)
                            .foregroundColor(.secondary)
                    }
                    .padding(.horizontal, 4)
                }
            } compactLeading: {
                Image(systemName: "bell.fill")
                    .foregroundColor(.cyan)
                    .padding(.leading, 2)
            } compactTrailing: {
                HoloAiringTimerView(airingDate: context.state.airingDate, compact: true)
                    .padding(.trailing, 2)
            } minimal: {
                Image(systemName: "bell.fill")
                    .foregroundColor(.cyan)
            }
            .keylineTint(.cyan)
        }
    }
}

@main
struct HoloLiveActivityBundle: WidgetBundle {
    var body: some Widget {
        if #available(iOS 16.1, *) {
            HoloAiringLiveActivity()
        }
    }
}
