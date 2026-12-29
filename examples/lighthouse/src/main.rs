//! Play the same game the tests start without a window.

fn main() -> thrum::Result {
    thrum_lighthouse::game().run()
}
