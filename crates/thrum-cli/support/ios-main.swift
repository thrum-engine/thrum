
@_cdecl("thrum_ios_request_orientation")
func thrumIOSRequestOrientation(_ mode: Int32) {
    DispatchQueue.main.async {
        guard let scene = SceneBridge.connectedScene else { return }
        let mask: UIInterfaceOrientationMask
        switch mode {
        case 1: mask = .landscapeLeft
        case 2: mask = .landscapeRight
        default: mask = .portrait
        }
        scene.requestGeometryUpdate(.iOS(interfaceOrientations: mask)) { _ in }
    }
}

@_silgen_name("thrum_mobile_start")
private func thrumMobileStart()

struct MobileApplication: ThrumMobileApplication {
    static func start() {
        thrumMobileStart()
    }
}
