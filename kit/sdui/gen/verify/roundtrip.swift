// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
//
// Reads every conformance document with the generated models, writes it back, and checks nothing
// was lost or changed. Run by kit/sdui/gen/verify/verify.sh.
import Foundation

@main struct Main {
  static func main() throws {
    let dir = URL(fileURLWithPath: CommandLine.arguments[1])
    var documents = 0, failed = 0
    for file in try FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil) where file.pathExtension == "json" {
      guard let top = try JSONSerialization.jsonObject(with: Data(contentsOf: file)) as? [String: Any],
            let expected = top["expected"] as? [String: Any], expected["notFound"] as? Bool != true,
            let document = expected["document"] as? [String: Any] else { continue }
      documents += 1
      do {
        let decoded = try JSONDecoder().decode(SDUI.Document.self, from: JSONSerialization.data(withJSONObject: document))
        let back = try JSONSerialization.jsonObject(with: JSONEncoder().encode(decoded)) as! NSDictionary
        if !back.isEqual(to: document) { failed += 1; print("\(file.lastPathComponent): changed by a round trip") }
      } catch { failed += 1; print("\(file.lastPathComponent): \(error)") }
    }
    print("swift: \(documents) documents, \(failed) failed")
    exit(failed == 0 && documents > 100 ? 0 : 1)
  }
}
