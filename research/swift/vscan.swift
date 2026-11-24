// vscan: Apple Vision over a list of frame images (paths on stdin, one per line).
// Prints one JSON object per line: faces (VNDetectFaceRectanglesRequest) and on-screen text with per-word boxes
// (VNRecognizeTextRequest, English + Hindi). Boxes are normalised, origin top-left.
// usage: vscan [--no-text] [--no-faces] [--langs en-US,hi-IN] < paths
import Foundation
import Vision
import ImageIO

var doText = true, doFaces = true
var langs = ["en-US", "hi-IN"]
var args = Array(CommandLine.arguments.dropFirst())
while !args.isEmpty {
    let a = args.removeFirst()
    if a == "--no-text" { doText = false }
    else if a == "--no-faces" { doFaces = false }
    else if a == "--langs", !args.isEmpty { langs = args.removeFirst().split(separator: ",").map(String.init) }
}

func box(_ r: CGRect) -> [Double] { [Double(r.minX), Double(1 - r.maxY), Double(r.width), Double(r.height)] }

func scan(_ path: String) -> [String: Any] {
    var out: [String: Any] = ["f": path]
    guard let src = CGImageSourceCreateWithURL(URL(fileURLWithPath: path) as CFURL, nil),
          let img = CGImageSourceCreateImageAtIndex(src, 0, nil) else { out["error"] = "unreadable"; return out }
    let handler = VNImageRequestHandler(cgImage: img, options: [:])
    var reqs: [VNRequest] = []
    let faceReq = VNDetectFaceRectanglesRequest()
    let textReq = VNRecognizeTextRequest()
    if doFaces { reqs.append(faceReq) }
    if doText {
        textReq.recognitionLevel = .accurate
        textReq.usesLanguageCorrection = false   // stylised captions and Hinglish: do not "fix" them
        textReq.revision = VNRecognizeTextRequestRevision3
        textReq.recognitionLanguages = langs
        textReq.minimumTextHeight = 0.012
        reqs.append(textReq)
    }
    do { try handler.perform(reqs) } catch { out["error"] = "\(error)" }
    if doFaces {
        out["faces"] = (faceReq.results ?? []).map { f in ["b": box(f.boundingBox), "c": Double(f.confidence)] as [String: Any] }
    }
    if doText {
        var lines: [[String: Any]] = []
        for obs in textReq.results ?? [] {
            guard let cand = obs.topCandidates(1).first else { continue }
            let s = cand.string
            var words: [[String: Any]] = []
            var idx = s.startIndex
            for w in s.split(separator: " ", omittingEmptySubsequences: true) {
                guard let r = s.range(of: w, range: idx..<s.endIndex) else { continue }
                idx = r.upperBound
                if let wb = try? cand.boundingBox(for: r) { words.append(["t": String(w), "b": box(wb.boundingBox)]) }
            }
            lines.append(["t": s, "c": Double(cand.confidence), "b": box(obs.boundingBox), "w": words])
        }
        out["text"] = lines
    }
    return out
}

let paths = (String(data: FileHandle.standardInput.readDataToEndOfFile(), encoding: .utf8) ?? "").split(separator: "\n").map(String.init)
var results = [Data?](repeating: nil, count: paths.count)
let lock = NSLock()
DispatchQueue.concurrentPerform(iterations: paths.count) { i in
    let d = try? JSONSerialization.data(withJSONObject: scan(paths[i]), options: [])
    lock.lock(); results[i] = d; lock.unlock()
}
for d in results { if let d = d, let s = String(data: d, encoding: .utf8) { print(s) } }
