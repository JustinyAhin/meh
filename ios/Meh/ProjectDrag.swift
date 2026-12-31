import SwiftUI
import UIKit

struct ProjectDrag {
    let source: Int
    let count: Int
    let bounds: CGRect
    let height: CGFloat
    let start: CGPoint
    private var moved = false
    var point: CGPoint {
        didSet {
            if abs(point.y - start.y) > 6 { moved = true }
        }
    }
    var top: CGFloat

    init(source: Int, count: Int, size: CGSize, height: CGFloat, at point: CGPoint) {
        self.source = source
        self.count = count
        bounds = CGRect(origin: .zero, size: size)
        self.height = height
        start = point
        self.point = point
        top = point.y - (CGFloat(source) + 0.5) * height
    }

    var target: Int? {
        guard moved, bounds.contains(point) else { return nil }
        let index = Int(floor((point.y - top) / height))
        return (0..<count).contains(index) && index != source ? index : nil
    }

    var scrollStep: CGFloat {
        guard moved, bounds.contains(point) else { return 0 }
        if point.y < height, top < 0 { return min(-top, 6) }
        let bottom = top + CGFloat(count) * height
        if point.y > bounds.height - height, bottom > bounds.height {
            return max(bounds.height - bottom, -6)
        }
        return 0
    }
}

struct ProjectHold: UIViewRepresentable {
    let frame: CGRect
    let tap: () -> Void
    let began: (CGPoint) -> Void
    let changed: (CGPoint) -> Void
    let ended: (CGPoint?) -> Void

    func makeUIView(context: Context) -> Header {
        Header(self)
    }

    func updateUIView(_ view: Header, context: Context) {
        view.hold = self
    }

    final class Header: UIView {
        var hold: ProjectHold

        init(_ hold: ProjectHold) {
            self.hold = hold
            super.init(frame: .zero)
            addGestureRecognizer(UITapGestureRecognizer(target: self, action: #selector(tapped)))
            addGestureRecognizer(UILongPressGestureRecognizer(target: self, action: #selector(pressed)))
        }

        required init?(coder: NSCoder) { nil }

        @objc private func tapped() { hold.tap() }

        @objc private func pressed(_ recognizer: UILongPressGestureRecognizer) {
            let location = recognizer.location(in: nil)
            let point = CGPoint(x: location.x - hold.frame.minX, y: location.y - hold.frame.minY)
            switch recognizer.state {
            case .began:
                guard bounds.contains(recognizer.location(in: self)) else { return }
                hold.began(point)
            case .changed: hold.changed(point)
            case .ended: hold.ended(point)
            case .cancelled, .failed: hold.ended(nil)
            default: break
            }
        }
    }
}
