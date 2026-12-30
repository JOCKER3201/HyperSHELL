// hyper-shell, no QML counterpart: the About page's tests (docs/SETTINGS.md section 5.16, test code L): the parsers
// on text written from the formats' manual pages, and the collector on a fixture root with invented values.
//
// Owner: settings-system.

use std::fs;

use super::*;
use crate::services::{ServiceConfig, Services};
use crate::testing::tmp_dir;

#[test]
fn os_release_follows_os_release_5() {
    let text = "# comment\nNAME=\"Example Linux\"\nVERSION='1.2 (Test)'\nPRETTY_NAME=\"Example \\\"Linux\\\" 1.2\"\nLOGO=example-logo\n";
    let os = parse_os_release(text);
    assert_eq!(os.name, "Example \"Linux\" 1.2");
    assert_eq!(os.logo.as_deref(), Some("example-logo"));
    // Without PRETTY_NAME: NAME and VERSION.
    let os = parse_os_release("NAME=Example\nVERSION=\"2\"\n");
    assert_eq!(os.name, "Example 2");
    assert_eq!(os.logo, None);
    assert_eq!(os.build_id, None);
    // BUILD_ID, the build of the operating system.
    let os = parse_os_release("NAME=Example\nBUILD_ID=\"2026.12.26\"\n");
    assert_eq!(os.build_id.as_deref(), Some("2026.12.26"));
    assert_eq!(parse_os_release("BUILD_ID=\n").build_id, None);
    assert_eq!(parse_os_release("").name, "Linux");
}

#[test]
fn the_processor_line_has_no_trademarks_nor_clock_and_counts_threads() {
    let text = "processor\t: 0\nvendor_id\t: ExampleVendor\nmodel name\t: Example(R) Core(TM) X1-100 CPU @ 3.40GHz\n\nprocessor\t: 1\nmodel name\t: Example(R) Core(TM) X1-100 CPU @ 3.40GHz\n";
    assert_eq!(
        parse_cpuinfo(text).as_deref(),
        Some("Example Core X1-100 × 2")
    );
    // One processor: no count.
    assert_eq!(
        parse_cpuinfo("processor : 0\nmodel name : Plain Chip\n").as_deref(),
        Some("Plain Chip")
    );
    assert_eq!(parse_cpuinfo("nothing useful\n"), None);
}

#[test]
fn memory_is_mem_total_in_gibibytes() {
    // 16 777 216 kB is exactly 16 GiB.
    assert_eq!(
        parse_meminfo("MemTotal:       16777216 kB\nMemFree: 1 kB\n").as_deref(),
        Some("16.0 GiB")
    );
    assert_eq!(
        parse_meminfo("MemTotal: 2048 kB\n").as_deref(),
        Some("2.0 MiB")
    );
    assert_eq!(parse_meminfo("MemFree: 1 kB\n"), None);
}

#[test]
fn capacity_uses_decimal_units() {
    assert_eq!(format_capacity(500_107_862_016), "500.1 GB");
    assert_eq!(format_capacity(2_000_398_934_016), "2.0 TB");
    assert_eq!(format_capacity(999), "999 B");
}

#[test]
fn graphics_are_named_through_pci_ids_else_by_their_ids() {
    // A database of invented vendors and devices in pci.ids's layout.
    let database = "# a comment\n1234  Example Graphics Inc.\n\t0001  Old Device\n\t5678  ExGPU [Example Series 9]\n\t\t1234 5678  Subsystem\n4321  Other Inc.\n\t5678  Wrong Device\nC 03  Display controller\n\t00  VGA\n";
    let id = PciId {
        vendor: 0x1234,
        device: 0x5678,
    };
    assert_eq!(
        pci_names(database, &id),
        (
            Some("Example Graphics Inc.".to_owned()),
            Some("ExGPU [Example Series 9]".to_owned())
        )
    );
    // The marketing name already starts with the vendor's first word: not repeated.
    assert_eq!(gpu_name(Some(database), &id), "Example Series 9");
    let plain = "1234  Brand Inc.\n\t5678  Plain Name\n";
    assert_eq!(gpu_name(Some(plain), &id), "Brand Plain Name");
    // A vendor the database has, a device it lacks.
    let unknown_device = PciId {
        vendor: 0x1234,
        device: 0x9999,
    };
    assert_eq!(
        gpu_name(Some(database), &unknown_device),
        "Example Graphics Inc. (1234:9999)"
    );
    // No database: the ids.
    assert_eq!(gpu_name(None, &id), "Graphics device 1234:5678");
}

#[test]
fn drm_cards_are_read_without_their_connectors_and_duplicates() {
    let dir = tmp_dir("about-drm");
    let drm = dir.join("sys/class/drm");
    for (card, vendor, device) in [
        ("card1", "0x1234", "0x5678"),
        ("card0", "0x1234", "0x5678"),
        ("card2", "0x4321", "0x0001"),
    ] {
        let path = drm.join(card).join("device");
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("vendor"), format!("{vendor}\n")).unwrap();
        fs::write(path.join("device"), format!("{device}\n")).unwrap();
    }
    // A connector directory shares the prefix and is not a card.
    fs::create_dir_all(drm.join("card0-DP-1")).unwrap();
    fs::create_dir_all(drm.join("renderD128")).unwrap();
    assert_eq!(
        gpu_ids(&drm),
        vec![
            PciId {
                vendor: 0x1234,
                device: 0x5678
            },
            PciId {
                vendor: 0x4321,
                device: 0x0001
            }
        ]
    );
    assert!(gpu_ids(&dir.join("absent")).is_empty());
}

#[test]
fn the_compositor_version_comes_from_the_json() {
    assert_eq!(
        parse_compositor_version(r#"{"branch":"main","version":"0.0.1","tag":"v0.0.1"}"#)
            .as_deref(),
        Some("HyperWM 0.0.1")
    );
    assert_eq!(
        parse_compositor_version(r#"{"tag":"v0.0.1"}"#).as_deref(),
        Some("HyperWM 0.0.1")
    );
    assert_eq!(parse_compositor_version("not json"), None);
    assert_eq!(parse_compositor_version("{}"), None);
}

#[test]
fn the_os_type_is_the_width_of_the_machine() {
    // uname -m of the usual machines.
    for machine in ["x86_64", "aarch64", "riscv64", "ppc64le", "s390x", "mips64"] {
        assert_eq!(os_type_of(machine), "64-bit", "{machine}");
    }
    for machine in ["i386", "i686", "armv7l", "arm", "riscv32"] {
        assert_eq!(os_type_of(machine), "32-bit", "{machine}");
    }
    // A machine this does not know is shown as it is.
    assert_eq!(os_type_of("Fixture-Machine"), "fixture-machine");
}

#[test]
fn the_device_name_cannot_be_changed_and_says_why() {
    let page = page();
    let row = page.row("about/device-name").expect("the device name row");
    assert_eq!(row.read_only, Some(NO_HOSTNAMED));
    assert!(NO_HOSTNAMED.contains("hostnamed"));
    // The other facts are plain facts: no reason is needed.
    assert_eq!(page.row("about/kernel").unwrap().read_only, None);
}

#[test]
fn the_facts_are_collected_from_the_fixture_root() {
    let dir = tmp_dir("about-facts");
    let config = ServiceConfig::headless(&dir);
    let root = config.root.clone();
    for (path, text) in [
        ("etc/hostname", "fixture-host\n"),
        (
            "etc/os-release",
            "PRETTY_NAME=\"Fixture OS 3\"\nLOGO=fixture-logo\nBUILD_ID=fixture-build-7\n",
        ),
        ("sys/class/dmi/id/sys_vendor", "Fixture Systems Ltd.\n"),
        ("sys/class/dmi/id/product_name", "Fixture Model 9\n"),
        ("sys/class/dmi/id/bios_version", "F.12\n"),
        (
            "proc/cpuinfo",
            "processor : 0\nmodel name : Fixture Chip\nprocessor : 1\nmodel name : Fixture Chip\n",
        ),
        ("proc/meminfo", "MemTotal: 8388608 kB\n"),
        (
            "usr/share/hwdata/pci.ids",
            "1234  Fixture Graphics\n\t5678  Fixture GPU [Fixture One]\n",
        ),
        ("sys/class/drm/card0/device/vendor", "0x1234\n"),
        ("sys/class/drm/card0/device/device", "0x5678\n"),
    ] {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let services = Services::new(config, None);
    let facts = collect(&services);
    assert_eq!(facts.device_name, "fixture-host");
    assert_eq!(facts.os.name, "Fixture OS 3");
    assert_eq!(facts.os.logo.as_deref(), Some("fixture-logo"));
    assert_eq!(facts.os.build_id.as_deref(), Some("fixture-build-7"));
    assert_eq!(
        facts.hardware_model.as_deref(),
        Some("Fixture Systems Ltd. Fixture Model 9")
    );
    assert_eq!(facts.firmware.as_deref(), Some("F.12"));
    // Firmware strings of a real machine, no flags line in the fixture's processor file: real hardware.
    assert_eq!(facts.virtualization, Virtualization::None);
    assert_eq!(facts.processor, "Fixture Chip × 2");
    assert_eq!(facts.memory, "8.0 GiB");
    assert_eq!(facts.graphics, ["Fixture One"]);
    // The kernel's release and the disk size come from the running system: not empty.
    assert!(!facts.kernel.is_empty());
    // The OS type is the kernel's machine width: 64 or 32 bit on every machine this runs on.
    assert_eq!(
        facts.os_type,
        os_type_of(&rustix::system::uname().machine().to_string_lossy())
    );
    assert!(facts.disk.ends_with("B"), "{}", facts.disk);
    assert_eq!(shell_line(), "hyper-shell 0.0.1, HyperDE");
}

#[test]
fn without_files_the_facts_fall_back() {
    let dir = tmp_dir("about-bare");
    let services = Services::new(ServiceConfig::headless(&dir), None);
    let facts = collect(&services);
    assert_eq!(facts.os.name, "Linux");
    assert_eq!(facts.memory, "Unknown");
    assert!(facts.graphics.is_empty());
    assert_eq!(facts.hardware_model, None);
    assert_eq!(facts.firmware, None);
    assert_eq!(facts.os.build_id, None);
    assert_eq!(facts.virtualization, Virtualization::Unknown);
    assert!(
        !facts.device_name.is_empty(),
        "the kernel's node name stands in"
    );
    assert!(!facts.processor.is_empty(), "the machine type stands in");
}

#[test]
fn the_page_has_the_contracts_rows() {
    let page = page();
    assert_eq!(page.id, "about");
    assert_eq!(page.category, "about");
    let ids: Vec<&str> = page.rows().map(|row| row.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "about/device-name",
            "about/os",
            "about/os-build",
            "about/os-type",
            "about/kernel",
            "about/updates",
            "about/hardware-model",
            "about/firmware",
            "about/processor",
            "about/memory",
            "about/graphics",
            "about/disk",
            "about/virtualization",
            "about/windowing",
            "about/compositor",
            "about/shell"
        ]
    );
    // Info rows only: nothing here writes.
    assert!(page.placed_keys().is_empty());
}

/// A fixture DMI directory with the given fields.
fn dmi_dir(name: &str, fields: &[(&str, &str)]) -> std::path::PathBuf {
    let dir = tmp_dir(name).join("dmi");
    fs::create_dir_all(&dir).unwrap();
    for (field, value) in fields {
        fs::write(dir.join(field), format!("{value}\n")).unwrap();
    }
    dir
}

#[test]
fn the_hardware_model_is_the_vendor_and_the_product_without_placeholders() {
    let dmi = dmi_dir(
        "about-dmi-model",
        &[("sys_vendor", "Example Corp"), ("product_name", "Laptop 5")],
    );
    assert_eq!(
        hardware_model_of(&dmi).as_deref(),
        Some("Example Corp Laptop 5")
    );
    // A product that already starts with the vendor's name does not repeat it.
    let dmi = dmi_dir(
        "about-dmi-repeat",
        &[("sys_vendor", "Example"), ("product_name", "Example Tower")],
    );
    assert_eq!(hardware_model_of(&dmi).as_deref(), Some("Example Tower"));
    // Firmware that leaves the system's fields as makers' placeholders: the board's name stands in.
    let dmi = dmi_dir(
        "about-dmi-board",
        &[
            ("sys_vendor", "To Be Filled By O.E.M."),
            ("product_name", "System Product Name"),
            ("board_vendor", "Board Maker"),
            ("board_name", "B-100"),
        ],
    );
    assert_eq!(
        hardware_model_of(&dmi).as_deref(),
        Some("Board Maker B-100")
    );
    // Nothing filled in: none; and no directory: none.
    let dmi = dmi_dir(
        "about-dmi-none",
        &[("sys_vendor", "Default string"), ("product_name", "")],
    );
    assert_eq!(hardware_model_of(&dmi), None);
    assert_eq!(hardware_model_of(&dmi.join("absent")), None);
    // The firmware version is the first line of its field.
    let dmi = dmi_dir(
        "about-dmi-bios",
        &[("bios_version", "  1.2.3 \nsecond line")],
    );
    assert_eq!(dmi_field(&dmi, "bios_version").as_deref(), Some("1.2.3"));
    assert_eq!(dmi_field(&dmi, "bios_date"), None);
}

#[test]
fn virtualization_is_told_from_the_firmware_strings_and_the_processor_flag() {
    let guest = "flags\t\t: fpu vme hypervisor lahf_lm\n";
    let real = "flags\t\t: fpu vme lahf_lm\n";
    let machine = |name: &str| Virtualization::Machine(name.to_owned());
    // The strings hypervisors write into the firmware's fields.
    for (vendor, product, expected) in [
        ("QEMU", "Standard PC (Q35 + ICH9, 2009)", "QEMU"),
        ("VMware, Inc.", "VMware Virtual Platform", "VMware"),
        ("VMware, Inc.", "VMware7,1", "VMware"),
        ("innotek GmbH", "VirtualBox", "VirtualBox"),
        (
            "Microsoft Corporation",
            "Virtual Machine",
            "Microsoft Hyper-V",
        ),
        ("Xen", "HVM domU", "Xen"),
        (
            "Parallels Software International Inc.",
            "Parallels Virtual Platform",
            "Parallels",
        ),
        ("Google", "Google Compute Engine", "Google Compute Engine"),
        ("Amazon EC2", "m5.large", "Amazon EC2"),
    ] {
        let dmi = dmi_dir(
            "about-virt-dmi",
            &[("sys_vendor", vendor), ("product_name", product)],
        );
        assert_eq!(
            detect_virtualization(&dmi, Some(real), None),
            machine(expected),
            "{vendor} / {product}"
        );
    }
    // A hypervisor that names itself nowhere: the processor's flag says it.
    let dmi = dmi_dir(
        "about-virt-flag",
        &[("sys_vendor", "Some Vendor"), ("product_name", "Some Box")],
    );
    assert_eq!(
        detect_virtualization(&dmi, Some(guest), None),
        machine("Virtual machine")
    );
    // Real hardware: strings that name no hypervisor and no flag (a word that merely contains "xen" is not Xen).
    let dmi = dmi_dir(
        "about-virt-real",
        &[
            ("sys_vendor", "Xenon Computers"),
            ("product_name", "Tower 1"),
        ],
    );
    assert_eq!(
        detect_virtualization(&dmi, Some(real), None),
        Virtualization::None
    );
    // /sys/hypervisor/type names a Xen guest whose firmware strings do not.
    assert_eq!(
        detect_virtualization(&dmi, Some(real), Some("xen\n")),
        machine("Xen")
    );
    // No flags line (another architecture) and firmware strings present: real hardware; nothing readable at all:
    // it cannot be told.
    assert_eq!(
        detect_virtualization(&dmi, Some("processor : 0\n"), None),
        Virtualization::None
    );
    let nothing = dmi_dir("about-virt-nothing", &[]);
    assert_eq!(
        detect_virtualization(&nothing, Some("processor : 0\n"), None),
        Virtualization::Unknown
    );
    assert_eq!(
        detect_virtualization(&nothing, None, None),
        Virtualization::Unknown
    );
    // A guest is told by the flag even when the firmware's directory is absent.
    assert_eq!(
        detect_virtualization(&nothing, Some(guest), None),
        machine("Virtual machine")
    );
    assert_eq!(hypervisor_flag(guest), Some(true));
    assert_eq!(hypervisor_flag(real), Some(false));
    assert_eq!(hypervisor_flag("processor : 0\n"), None);
}

#[test]
fn the_page_shows_the_new_facts_and_explains_each_one_that_is_missing() {
    use crate::pages::system::harness;
    // With the facts present: values, no reasons (Software updates always has its reason).
    let (services, dirs) = harness::services("about-rows-full");
    for (path, text) in [
        (
            "etc/os-release",
            "PRETTY_NAME=\"Fixture OS\"\nBUILD_ID=build-42\n",
        ),
        ("sys/class/dmi/id/sys_vendor", "QEMU\n"),
        ("sys/class/dmi/id/product_name", "Standard PC\n"),
        ("sys/class/dmi/id/bios_version", "rel-1.16\n"),
        (
            "proc/cpuinfo",
            "processor : 0\nmodel name : Fixture Chip\nflags : fpu hypervisor\n",
        ),
    ] {
        harness::write(&dirs.root.join(path), text);
    }
    let m = harness::mount(&page(), Some(services));
    assert_eq!(m.text("about/os-build"), "build-42");
    assert_eq!(m.text("about/hardware-model"), "QEMU Standard PC");
    assert_eq!(m.text("about/firmware"), "rel-1.16");
    assert_eq!(m.text("about/virtualization"), "QEMU");
    for id in [
        "about/os-build",
        "about/hardware-model",
        "about/firmware",
        "about/virtualization",
    ] {
        assert_eq!(m.row(id).reason(), None, "{id}");
    }
    assert_eq!(
        m.row("about/updates").reason().as_deref(),
        Some(NO_SOFTWARE_UPDATES)
    );
    assert_eq!(m.text("about/updates"), "Unavailable");

    // With none of them: the value says so and every row gives its reason.
    let (services, dirs) = harness::services("about-rows-bare");
    harness::write(
        &dirs.root.join("etc/os-release"),
        "PRETTY_NAME=\"Bare OS\"\n",
    );
    let m = harness::mount(&page(), Some(services));
    for (id, reason) in [
        ("about/os-build", NO_OS_BUILD),
        ("about/hardware-model", NO_HARDWARE_MODEL),
        ("about/firmware", NO_FIRMWARE_VERSION),
        ("about/virtualization", NO_VIRTUALIZATION),
    ] {
        assert_eq!(m.text(id), "Unknown", "{id}");
        assert_eq!(m.row(id).reason().as_deref(), Some(reason), "{id}");
    }
}
