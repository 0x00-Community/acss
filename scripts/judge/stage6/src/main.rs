use std::path::Path;
use std::sync::Arc;

use acde::render::{Document, Loader, Options};

const FRAMES: u32 = 10;

fn url_of(dir: &Path) -> String {
    let freeze = std::fs::read_to_string(dir.join("freeze.json")).unwrap_or_default();
    freeze
        .split_once("\"url\": \"")
        .and_then(|(_, rest)| rest.split_once('"'))
        .map_or("https://page.invalid/".to_owned(), |(url, _)| url.to_owned())
}

fn main() {
    if let Some(gpu) = acde::gpu::Gpu::shared() {
        gpu.set_compositor(Arc::new(acde::vello::VelloCompositor));
    }
    let mut args = std::env::args().skip(1);
    let out = args.next().expect("OUT_DIR");
    std::fs::create_dir_all(&out).unwrap();
    for dir in args {
        let dir = Path::new(&dir);
        let name = dir.file_name().unwrap().to_string_lossy().to_string();
        let html = std::fs::read_to_string(dir.join("index.inlined.html")).unwrap();
        let options = Options { base_url: Some(url_of(dir)), loader: Some(Loader::new(drop)), ..Default::default() };
        let document = Document::new(1280, 800, 1.0, &options).unwrap();
        document.dom().parse_document(&html).unwrap();
        let start = std::time::Instant::now();
        let dom = document.dom();
        let root = dom
            .get_elements_by_tag_name_ns(dom.document(), "http://www.w3.org/1999/xhtml", "html")
            .ok()
            .and_then(|found| found.first().copied())
            .unwrap_or(dom.document());
        let mut last: Option<Vec<u8>> = None;
        let mut frames = 0;
        for k in 0..FRAMES {
            if let Err(e) = dom.scroll_to(root, 0.0, f64::from(k * 800), false) {
                eprintln!("{name}: scroll {e}");
                break;
            }
            let rgba = acde::render::gpu::rasterize(document.scene(), (1280, 800));
            if last.as_ref() == Some(&rgba) {
                break;
            }
            let png = acde::render::encode_png(1280, 800, &rgba).unwrap();
            std::fs::write(Path::new(&out).join(format!("{name}-{k}.rgba")), &rgba).unwrap();
            std::fs::write(Path::new(&out).join(format!("{name}-{k}.png")), &png).unwrap();
            last = Some(rgba);
            frames += 1;
        }
        eprintln!("PAGE {name} frames={frames} {:?}", start.elapsed());
    }
}
