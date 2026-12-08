use crate::MainWindow;
use image::ImageDecoder;
use slint::ComponentHandle;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static GENERATION: AtomicU64 = AtomicU64::new(0);

fn load_photo(path: &Path) -> anyhow::Result<image::RgbaImage> {
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(128 * 1024 * 1024);
    let mut reader = image::ImageReader::open(path)?.with_guessed_format()?;
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut photo = image::DynamicImage::from_decoder(decoder)?;
    photo.apply_orientation(orientation);
    Ok(photo.thumbnail(1400, 900).into_rgba8())
}

pub(super) fn wire(window: &MainWindow) {
    let weak = window.as_weak();
    window.on_preview_photo(move |path| {
        let Some(window) = weak.upgrade() else { return };
        let request = GENERATION.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        window.set_quick_image(slint::Image::default());
        window.set_quick_error("".into());
        if path.is_empty() {
            return;
        }
        let path = path.to_string();
        let weak = weak.clone();
        std::thread::spawn(move || {
            let result = load_photo(Path::new(path.as_str()));
            let _ = weak.upgrade_in_event_loop(move |window| {
                if GENERATION.load(Ordering::Relaxed) != request {
                    return;
                }
                match result {
                    Ok(photo) => {
                        let pixels =
                            slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                                photo.as_raw(),
                                photo.width(),
                                photo.height(),
                            );
                        window.set_quick_image(slint::Image::from_rgba8(pixels));
                    }
                    Err(err) => {
                        eprintln!("photo preview error: {err}");
                        window.set_quick_error("Unable to preview this image".into());
                    }
                }
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::platform::{Key, Platform, WindowAdapter, WindowEvent};
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn quicklook_space_toggles_and_repeats_keep_the_photo() {
        struct TestPlatform;
        impl Platform for TestPlatform {
            fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
                Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
            }
        }
        slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
        let window = MainWindow::new().unwrap();
        let requests = Rc::new(RefCell::new(Vec::new()));
        let recorded = requests.clone();
        let weak = window.as_weak();
        window.on_preview_photo(move |path| {
            recorded.borrow_mut().push(path.to_string());
            let window = weak.upgrade().unwrap();
            let image = if path.is_empty() {
                slint::Image::default()
            } else {
                slint::Image::from_rgba8(slint::SharedPixelBuffer::new(2, 2))
            };
            window.set_quick_image(image);
        });
        window.set_mode(4);
        window.set_files(
            Rc::new(slint::VecModel::from(vec![
                crate::FileItem {
                    path: "first.png".into(),
                    kind: 8,
                    ..Default::default()
                },
                crate::FileItem {
                    path: "second.png".into(),
                    kind: 8,
                    ..Default::default()
                },
            ]))
            .into(),
        );
        window.invoke_focus_input();
        slint::platform::update_timers_and_animations();
        window.set_sel(0);
        window
            .window()
            .dispatch_event(WindowEvent::KeyPressed { text: " ".into() });
        slint::platform::update_timers_and_animations();
        assert!(window.get_quick_open());
        for _ in 0..5 {
            window
                .window()
                .dispatch_event(WindowEvent::KeyPressRepeated { text: " ".into() });
            slint::platform::update_timers_and_animations();
        }
        window
            .window()
            .dispatch_event(WindowEvent::KeyReleased { text: " ".into() });
        slint::platform::update_timers_and_animations();
        assert!(window.get_quick_open());
        assert_eq!(window.get_quick_image().size().width, 2);
        assert_eq!(&*requests.borrow(), &["first.png"]);

        window.window().dispatch_event(WindowEvent::KeyPressed {
            text: Key::RightArrow.into(),
        });
        window.window().dispatch_event(WindowEvent::KeyReleased {
            text: Key::RightArrow.into(),
        });
        slint::platform::update_timers_and_animations();
        assert_eq!(window.get_sel(), 1);
        assert_eq!(&*requests.borrow(), &["first.png", "second.png"]);
        assert_eq!(window.get_quick_image().size().width, 2);

        window
            .window()
            .dispatch_event(WindowEvent::KeyPressed { text: " ".into() });
        window
            .window()
            .dispatch_event(WindowEvent::KeyReleased { text: " ".into() });
        slint::platform::update_timers_and_animations();
        assert!(!window.get_quick_open());
        assert_eq!(&*requests.borrow(), &["first.png", "second.png", ""]);
        window
            .window()
            .dispatch_event(WindowEvent::KeyPressed { text: " ".into() });
        window
            .window()
            .dispatch_event(WindowEvent::KeyReleased { text: " ".into() });
        window.window().dispatch_event(WindowEvent::KeyPressed {
            text: Key::Escape.into(),
        });
        slint::platform::update_timers_and_animations();
        assert!(!window.get_quick_open());
    }

    #[test]
    fn photo_preview_scales_and_handles_bad_files() {
        let dir = std::env::temp_dir().join(format!("luma_quicklook_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("photo.png");
        image::RgbImage::new(1600, 800).save(&path).unwrap();
        let photo = load_photo(&path).unwrap();
        assert_eq!(photo.dimensions(), (1400, 700));
        std::fs::write(&path, b"broken image").unwrap();
        assert!(load_photo(&path).is_err());
        assert!(load_photo(&dir.join("missing.png")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
