/// Stamps the code that reads Jedi Academy's shaders into the shader-to-texture
/// map kept in the store (`ja_files::shader_textures`) as `KJK_JA_SHADERS`:
/// FNV-1a over the files' bytes.
fn main() {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for path in ["src/ja_files.rs", "../fmt_ja/src/shader.rs"] {
        println!("cargo:rerun-if-changed={path}");
        for byte in std::fs::read(path).unwrap_or_else(|_| Vec::new()) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    println!("cargo:rustc-env=KJK_JA_SHADERS={hash:016x}");
}
