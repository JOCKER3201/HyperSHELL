// Ported from hyper-shell (Apache-2.0):
//   Core/js/torch.js
//   tests/qml/tst_torch.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// PORT: the listing's numbers are `f64` as JS numbers are; `pick_torch` returns an `Option`.

use crate::js::{string_to_number, trim};

// The flashlight: a torch LED in the kernel's LED class (Documentation/leds/leds-class-flash.rst names flash LEDs
// "<device>:flash" or "<device>:torch" and gives them flash_* files). SystemUI's FlashlightTile is offered only where
// the camera has a flash unit (FlashlightController.hasFlashlight); here where such a LED can be written. Pure
// functions, tested in tests/qml/tst_torch.qml.

/// A LED of the listing.
#[derive(Debug, Clone, PartialEq)]
pub struct Led {
    pub name: String,
    pub files: Vec<String>,
    pub writable: bool,
    pub max_brightness: f64,
    pub brightness: f64,
}

// Whether a LED (its directory name and the names of its files) is a torch.
pub fn is_torch<F: AsRef<str>>(name: &str, files: &[F]) -> bool {
    name.ends_with(":torch")
        || name.ends_with(":flash")
        || files.iter().any(|file| file.as_ref() == "flash_strobe")
}

// `Number(text) || fallback`
fn number_or(text: Option<&str>, fallback: f64) -> f64 {
    let number = string_to_number(text.unwrap_or(""));
    if number.is_nan() || number == 0.0 {
        fallback
    } else {
        number
    }
}

// The listing Core/Torch.qml prints, one LED a line: name, its files (comma-separated), whether brightness is
// writable (1/0), max_brightness, brightness, separated by tabs. Returns [{name, files, writable, maxBrightness,
// brightness}].
pub fn parse_led_listing(text: &str) -> Vec<Led> {
    text.split('\n')
        .filter(|line| !trim(line).is_empty())
        .map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            Led {
                name: fields.first().copied().unwrap_or("").to_string(),
                files: fields
                    .get(1)
                    .copied()
                    .unwrap_or("")
                    .split(',')
                    .filter(|file| !file.is_empty())
                    .map(String::from)
                    .collect(),
                writable: fields.get(2).copied() == Some("1"),
                max_brightness: number_or(fields.get(3).copied(), 1.0),
                brightness: number_or(fields.get(4).copied(), 0.0),
            }
        })
        .filter(|led| !led.name.is_empty())
        .collect()
}

// The torch to use: the first writable torch LED, or null (the tile is not offered then).
pub fn pick_torch(leds: &[Led]) -> Option<&Led> {
    leds.iter()
        .find(|led| led.writable && is_torch(&led.name, &led.files))
}

#[cfg(test)]
mod tests {
    use super as torch;
    use crate::test_util::assert_close;

    // The flashlight's LED: which LEDs are torches, the listing Core/Torch.qml prints, the one picked.

    #[test]
    fn is_torch() {
        assert!(torch::is_torch("white:torch", &["brightness"]));
        assert!(torch::is_torch("led0:flash", &[] as &[&str]));
        assert!(torch::is_torch(
            "camera-led",
            &["brightness", "flash_strobe"]
        ));
        assert!(!torch::is_torch("input3::capslock", &["brightness"]));
        assert!(!torch::is_torch("torchlight", &["brightness"]));
        assert!(!torch::is_torch("", &[] as &[&str]));
    }

    #[test]
    fn parse_led_listing() {
        let leds = torch::parse_led_listing(
            "input3::capslock\tbrightness,max_brightness,trigger\t0\t1\t0\nwhite:torch\tbrightness,max_brightness\t1\t255\t0\n\n",
        );
        assert_eq!(leds.len(), 2);
        assert_eq!(leds[1].name, "white:torch");
        assert_eq!(leds[1].files, ["brightness", "max_brightness"]);
        assert!(leds[1].writable);
        assert_close(leds[1].max_brightness, 255.0);
        assert!(!leds[0].writable);
        assert_eq!(torch::parse_led_listing("").len(), 0);
    }

    #[test]
    fn pick_torch() {
        let leds = torch::parse_led_listing(
            "a:torch\tbrightness\t0\t1\t0\nb:flash\tbrightness\t1\t10\t0\nc::kbd\tbrightness\t1\t1\t0\n",
        );
        // A torch that cannot be written is skipped.
        assert_eq!(torch::pick_torch(&leds).unwrap().name, "b:flash");
        assert_eq!(torch::pick_torch(&leds[2..]), None);
        assert_eq!(torch::pick_torch(&[]), None);
    }
}
