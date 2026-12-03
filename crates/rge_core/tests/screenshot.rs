//! Screenshots: the request queue and `Image`.

use rge_core::Image;
use rge_core::prelude::*;

#[test]
fn screenshot_requests_wait_for_the_platform_layer() {
    let mut tree = SceneTree::new();
    assert!(tree.take_screenshot_requests().is_empty());
    tree.save_screenshot("user://a.png");
    tree.save_screenshot("user://b.png");
    let paths = tree.take_screenshot_requests();
    assert_eq!(paths.len(), 2);
    assert!(paths[0].ends_with("a.png"));
    assert!(tree.take_screenshot_requests().is_empty());
}

#[test]
fn image_pixels() {
    let image = Image {
        width: 2,
        height: 1,
        rgba: vec![255, 0, 0, 255, 0, 0, 255, 255],
    };
    assert_eq!(image.get_pixel(0, 0), Some(Color::rgba(1.0, 0.0, 0.0, 1.0)));
    assert_eq!(image.get_pixel(1, 0), Some(Color::rgba(0.0, 0.0, 1.0, 1.0)));
    assert_eq!(image.get_pixel(2, 0), None);
    assert_eq!(image.get_pixel(0, 1), None);
}

#[cfg(feature = "image")]
#[test]
fn images_save_as_png() {
    let image = Image {
        width: 2,
        height: 2,
        rgba: [10u8, 20, 30, 255].repeat(4),
    };
    let png = image.to_png().unwrap();
    assert_eq!(&png[1..4], b"PNG");
    let path = std::env::temp_dir().join("rge_screenshot_test.png");
    image.save_png(&path).unwrap();
    let mut textures = rge_core::Textures::default();
    let id = textures.load(&path, false).unwrap();
    assert_eq!(textures.size(id), Some((2, 2)));
    let bad = Image {
        width: 3,
        height: 3,
        rgba: vec![0; 4],
    };
    assert!(bad.to_png().is_err());
}
