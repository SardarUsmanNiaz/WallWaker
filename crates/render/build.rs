//! Compiles every shader to bytecode so the engine needs no compiler at run time.
use std::{env, fs, path::Path, slice};
use windows::{
    Win32::Graphics::Direct3D::{Fxc::*, ID3DBlob},
    core::{PCSTR, s},
};

fn compile(source: &str, name: &str, entry: PCSTR, target: PCSTR) -> Vec<u8> {
    let (mut code, mut errors): (Option<ID3DBlob>, Option<ID3DBlob>) = (None, None);
    let c_name = format!("{name}\0");
    let bytes = |b: &ID3DBlob| unsafe {
        slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()).to_vec()
    };
    let result = unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            PCSTR(c_name.as_ptr()),
            None,
            None,
            entry,
            target,
            D3DCOMPILE_OPTIMIZATION_LEVEL3 | D3DCOMPILE_ENABLE_STRICTNESS,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    if let Err(e) = result {
        let text = errors.map(|b| String::from_utf8_lossy(&bytes(&b)).into_owned());
        panic!("{name}: {e}\n{}", text.unwrap_or_default());
    }
    bytes(&code.expect("compiler returned no code"))
}

fn main() {
    println!("cargo:rerun-if-changed=shaders");
    let out = env::var("OUT_DIR").unwrap();
    let common = fs::read_to_string("shaders/common.hlsl").unwrap();
    let mut scenes = String::from("pub static SCENES: &[(&str, &[u8])] = &[\n");
    let mut names: Vec<_> = fs::read_dir("shaders").unwrap().map(|e| e.unwrap().path()).collect();
    names.sort();
    // Optimising shaders is slow, so give each one its own thread.
    let (out_dir, common) = (Path::new(&out), common.as_str());
    std::thread::scope(|scope| {
        for path in names {
            let stem = path.file_stem().unwrap().to_str().unwrap().to_owned();
            if stem == "common" {
                continue;
            }
            if let Some(scene) = stem.strip_prefix("scene_") {
                scenes += &format!("    (\"{scene}\", include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{stem}.cso\"))),\n");
            }
            scope.spawn(move || {
                let body = fs::read_to_string(&path).unwrap();
                let source = format!("{common}\n#line 1 \"{stem}.hlsl\"\n{body}");
                let code = compile(&source, &stem, s!("ps_main"), s!("ps_5_0"));
                fs::write(out_dir.join(format!("{stem}.cso")), code).unwrap();
            });
        }
        scope.spawn(move || {
            let code = compile(common, "common", s!("vs_main"), s!("vs_5_0"));
            fs::write(out_dir.join("fullscreen_vs.cso"), code).unwrap();
        });
    });
    fs::write(Path::new(&out).join("scenes.rs"), scenes + "];\n").unwrap();
}
