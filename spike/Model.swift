import FoundationModels

@main struct Probe {
    static func main() {
        if #available(macOS 26.0, *) {
            print("apple model availability: \(SystemLanguageModel.default.availability)")
        } else {
            print("apple model: macOS older than 26")
        }
    }
}
