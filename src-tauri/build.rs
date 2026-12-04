use tauri_build::{Attributes, DefaultPermissionRule, InlinedPlugin};

fn main() {
    println!("cargo:rustc-check-cfg=cfg(internal_enabled)");
    println!("cargo:rerun-if-env-changed=ENABLE_INTERNAL");

    let internal_enabled = std::env::var("ENABLE_INTERNAL").as_deref() == Ok("1");
    if internal_enabled {
        println!("cargo:rustc-cfg=internal_enabled");
    }

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/desktop_notifications/macos.m");
        cc::Build::new()
            .file("src/desktop_notifications/macos.m")
            .flag("-fobjc-arc")
            .compile("pepo_desktop_notifications");
        println!("cargo:rustc-link-arg=-Wl,-weak_framework,UserNotifications");
    }

    inbound_build::stamp();
    let attrs = Attributes::new()
        .plugin(
            "translate",
            InlinedPlugin::new()
                .commands(translate_build::COMMANDS)
                .default_permission(DefaultPermissionRule::AllowAllCommands),
        )
        .plugin(
            "inbound",
            InlinedPlugin::new()
                .commands(inbound_build::COMMANDS)
                .default_permission(DefaultPermissionRule::AllowAllCommands),
        )
        .plugin(
            "internal",
            InlinedPlugin::new()
                .commands(pepo_internal::COMMANDS)
                .default_permission(DefaultPermissionRule::AllowAllCommands),
        );

    tauri_build::try_build(attrs).expect("failed to run tauri build");

    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // Tauri supplies the Common Controls manifest for binaries and tests.
        println!("cargo:rustc-link-arg=/MANIFEST:NO");
    }
}
