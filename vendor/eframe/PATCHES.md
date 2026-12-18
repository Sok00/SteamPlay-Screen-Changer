# Local changes to eframe 0.31.1

This is eframe 0.31.1 from crates.io (MIT OR Apache-2.0, see LICENSE-MIT and
LICENSE-APACHE) with two changes, each marked "SteamPlay Screen Changer patch":

1. `src/native/run.rs`, `check_redraw_requests`: a hidden window gets no redraw.
   Windows never paints a hidden window, so eframe stayed on `ControlFlow::Poll`
   and used a whole CPU core while the app sat in the tray.
2. `src/native/epi_integration.rs`, `EpiIntegration::new`: a window created with
   `with_visible(false)` stays hidden after the first frame (start in the tray).
