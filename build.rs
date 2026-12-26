fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=packaging/windows/portview.rc");
        println!("cargo:rerun-if-changed=assets/icon.ico");
        // RC contains only ICON and VERSIONINFO (GPUI embeds the manifest itself).
        embed_resource::compile("packaging/windows/portview.rc", embed_resource::NONE);
    }
}
