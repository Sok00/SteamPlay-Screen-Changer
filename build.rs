// SPDX-License-Identifier: GPL-3.0-or-later
//! Embeds the icon and version info into the .exe.

fn main() {
    println!("cargo:rerun-if-changed=assets/generated/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/generated/icon.ico")
            .set("ProductName", "SteamPlay Screen Changer")
            .set("FileDescription", "SteamPlay Screen Changer")
            .set("LegalCopyright", "GPL-3.0-or-later");
        if let Err(e) = res.compile() {
            panic!("could not embed resources: {e}");
        }
    }
}
