import Foundation
import ActivityKit

@available(iOS 16.1, *)
public struct HoloAiringAttributes: ActivityAttributes {
    public struct ContentState: Codable, Hashable {
        public var airingDate: Date
        public var episode: Int
        public var statusText: String

        public init(airingDate: Date, episode: Int, statusText: String) {
            self.airingDate = airingDate
            self.episode = episode
            self.statusText = statusText
        }
    }

    public var anilistId: Int64
    public var title: String

    public init(anilistId: Int64, title: String) {
        self.anilistId = anilistId
        self.title = title
    }
}
