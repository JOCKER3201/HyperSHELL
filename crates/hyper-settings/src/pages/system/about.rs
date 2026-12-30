// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/AboutTab.qml
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: GNOME Settings' About on this system (docs/SETTINGS.md section 5.16) in the look of DMS's about tab (a card of
// rows with leading icons and one logo image): the device name, the hardware model, the firmware version, the
// operating system, its build and its type (32 or 64 bit), the processor, the memory, the graphics, the disk capacity,
// the virtualization, the kernel, the windowing system, the compositor and the shell, read from the system's files
// under the services' root; software updates are named as not managed here. Read-only. DMS's hero, its links and its
// release information are not ported.
//
// Owner: settings-system.

use std::path::Path;
use std::rc::Rc;

use hypertk::{Icon, ImageStatus, Item, Memo, Prop, Row};

use crate::controls::{Control, Kit, Placement, TextRole};
use crate::page::{Availability, PageContext, PageSpec, RowSpec, SectionSpec};
use crate::pages::system::support::{constant, read_text, state_of, unavailable_text};
use crate::services::Services;
use crate::style;

/// Why the device name cannot be changed (GNOME Settings lets the user rename the device).
pub const NO_HOSTNAMED: &str =
    "Renaming the device needs hostnamed, which this system does not have.";

/// Why Software updates cannot be offered (GNOME Settings' About opens GNOME Software for them).
pub const NO_SOFTWARE_UPDATES: &str = "Software updates are installed with the system's package manager; this window does not check for or install them.";

/// Why the hardware model is not shown.
pub const NO_HARDWARE_MODEL: &str = "The firmware does not report a vendor and product name (/sys/class/dmi/id has none that is filled in).";

/// Why the firmware version is not shown.
pub const NO_FIRMWARE_VERSION: &str =
    "The firmware does not report its version (/sys/class/dmi/id/bios_version is absent or empty).";

/// Why the operating system build is not shown.
pub const NO_OS_BUILD: &str = "This operating system does not set BUILD_ID in its os-release file.";

/// Why the virtualization is not shown.
pub const NO_VIRTUALIZATION: &str = "Neither the firmware's DMI data nor the processor's flags can be read, so whether this is a virtual machine cannot be told.";

/// The page (`about`).
pub fn page() -> PageSpec {
    PageSpec::new("about", "about", "About", "info")
        .hint("System, hardware, versions")
        .keywords(&[
            "system",
            "version",
            "hardware",
            "kernel",
            "processor",
            "cpu",
            "memory",
            "ram",
            "graphics",
            "gpu",
            "hostname",
            "device name",
            "operating system",
            "os",
            "model",
            "firmware",
            "bios",
            "build",
            "virtual machine",
            "updates",
        ])
        .section(
            SectionSpec::new(
                "System",
                vec![
                    RowSpec::info("about/device-name", "Device name", device_name)
                        .icon("computer")
                        .read_only(NO_HOSTNAMED),
                    RowSpec::custom("about/os", "Operating system", &[], build_operating_system)
                        .icon("deployed_code"),
                    RowSpec::info("about/os-build", "OS build", os_build)
                        .icon("build")
                        .available(os_build_availability),
                    RowSpec::info("about/os-type", "OS type", os_type).icon("developer_mode"),
                    RowSpec::info("about/kernel", "Kernel", kernel).icon("terminal"),
                    RowSpec::info("about/updates", "Software updates", unavailable_text)
                        .icon("system_update")
                        .read_only(NO_SOFTWARE_UPDATES),
                ],
            )
            .footer("Read from this system's files; nothing here can be changed."),
        )
        .section(SectionSpec::new(
            "Hardware",
            vec![
                RowSpec::info("about/hardware-model", "Hardware model", hardware_model)
                    .icon("devices")
                    .available(hardware_model_availability),
                RowSpec::info("about/firmware", "Firmware version", firmware)
                    .icon("memory")
                    .available(firmware_availability),
                RowSpec::info("about/processor", "Processor", processor).icon("memory"),
                RowSpec::info("about/memory", "Memory", memory).icon("memory_alt"),
                RowSpec::info("about/graphics", "Graphics", graphics).icon("developer_board"),
                RowSpec::info("about/disk", "Disk capacity", disk).icon("hard_drive"),
                RowSpec::info("about/virtualization", "Virtualization", virtualization)
                    .icon("cloud")
                    .available(virtualization_availability),
            ],
        ))
        .section(SectionSpec::new(
            "Desktop",
            vec![
                RowSpec::info("about/windowing", "Windowing system", windowing_system)
                    .icon("window"),
                RowSpec::info("about/compositor", "Compositor", compositor).icon("layers"),
                RowSpec::info("about/shell", "Shell", shell).icon("dashboard"),
            ],
        ))
}

// ---------------------------------------------------------------------------------------------------------------------
// The facts, read from files (all under the services' root)

/// `/etc/os-release`'s fields the page shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OsRelease {
    /// `PRETTY_NAME`, else `NAME` with `VERSION`, else `Linux`.
    pub name: String,
    /// `LOGO`: a themed icon name.
    pub logo: Option<String>,
    /// `BUILD_ID`: the build of the operating system, when the distribution sets one.
    pub build_id: Option<String>,
}

/// Parses `os-release` (the format of os-release(5): `KEY=value`, values optionally in single or double quotes, `\`
/// escapes in double quotes, `#` comments).
pub fn parse_os_release(text: &str) -> OsRelease {
    let field = |wanted: &str| -> Option<String> {
        text.lines().find_map(|line| {
            let (key, value) = line.trim().split_once('=')?;
            (key == wanted).then(|| unquote(value.trim()))
        })
    };
    let name = field("PRETTY_NAME")
        .filter(|name| !name.is_empty())
        .or_else(|| {
            let name = field("NAME").filter(|name| !name.is_empty())?;
            Some(
                match field("VERSION").filter(|version| !version.is_empty()) {
                    Some(version) => format!("{name} {version}"),
                    None => name,
                },
            )
        })
        .unwrap_or_else(|| "Linux".to_owned());
    OsRelease {
        name,
        logo: field("LOGO").filter(|logo| !logo.is_empty()),
        build_id: field("BUILD_ID").filter(|build| !build.is_empty()),
    }
}

/// A value of a shell-like assignment without its quotes.
fn unquote(value: &str) -> String {
    let bytes = value.as_bytes();
    if bytes.len() >= 2 && bytes[0] == b'\'' && bytes[bytes.len() - 1] == b'\'' {
        return value[1..value.len() - 1].to_owned();
    }
    if bytes.len() >= 2 && bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"' {
        let mut out = String::new();
        let mut chars = value[1..value.len() - 1].chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            } else {
                out.push(c);
            }
        }
        return out;
    }
    value.to_owned()
}

/// The processor line of `/proc/cpuinfo`: the model name without trademark marks and the clock suffix, times the
/// number of logical processors (`Example CPU 9 × 8`); `None` when there is neither.
pub fn parse_cpuinfo(text: &str) -> Option<String> {
    let count = text
        .lines()
        .filter(|line| line.split(':').next().map(str::trim) == Some("processor"))
        .count();
    let model = text.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        matches!(
            key.trim(),
            "model name" | "Hardware" | "Processor" | "cpu model"
        )
        .then(|| value.trim().to_owned())
        .filter(|value| !value.is_empty())
    })?;
    let mut name = model
        .replace("(R)", "")
        .replace("(TM)", "")
        .replace("(tm)", "");
    if let Some(at) = name.find(" CPU @") {
        name.truncate(at);
    }
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    Some(if count > 1 {
        format!("{name} × {count}")
    } else {
        name
    })
}

/// The memory line of `/proc/meminfo`: `MemTotal` in GiB with one decimal (`15.6 GiB`).
pub fn parse_meminfo(text: &str) -> Option<String> {
    let kib: f64 = text.lines().find_map(|line| {
        let value = line.strip_prefix("MemTotal:")?;
        value.trim().strip_suffix("kB")?.trim().parse().ok()
    })?;
    Some(format_bytes(
        kib * 1024.0,
        1024.0,
        &["B", "KiB", "MiB", "GiB", "TiB"],
    ))
}

/// A size with the largest unit under 1000 of that base's multiples (decimal: kB, MB, GB, TB; binary: KiB, ..).
pub fn format_bytes(bytes: f64, base: f64, units: &[&str]) -> String {
    let mut value = bytes;
    let mut unit = 0;
    while value >= base && unit + 1 < units.len() {
        value /= base;
        unit += 1;
    }
    if unit == 0 {
        format!("{value:.0} {}", units[0])
    } else {
        format!("{value:.1} {}", units[unit])
    }
}

/// The disk capacity as GNOME shows it: decimal units (`500.1 GB`).
pub fn format_capacity(bytes: u64) -> String {
    format_bytes(bytes as f64, 1000.0, &["B", "kB", "MB", "GB", "TB", "PB"])
}

/// One PCI id of a display controller of `/sys/class/drm/card*/device`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PciId {
    pub vendor: u16,
    pub device: u16,
}

/// Parses a sysfs id file (`0x10de`).
fn parse_hex_id(text: &str) -> Option<u16> {
    u16::from_str_radix(text.trim().trim_start_matches("0x"), 16).ok()
}

/// The graphics devices of `<root>/sys/class/drm` (`card0`, `card1`, …: not their connectors), in card order, without
/// duplicates.
pub fn gpu_ids(sys_drm: &Path) -> Vec<PciId> {
    let Ok(entries) = std::fs::read_dir(sys_drm) else {
        return Vec::new();
    };
    let mut cards: Vec<(u32, PciId)> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(number) = name
            .to_str()
            .and_then(|name| name.strip_prefix("card"))
            .and_then(|number| number.parse::<u32>().ok())
        else {
            continue;
        };
        let device = entry.path().join("device");
        let vendor = read_text(&device.join("vendor")).and_then(|text| parse_hex_id(&text));
        let id = read_text(&device.join("device")).and_then(|text| parse_hex_id(&text));
        if let (Some(vendor), Some(device)) = (vendor, id) {
            cards.push((number, PciId { vendor, device }));
        }
    }
    cards.sort_by_key(|(number, _)| *number);
    let mut ids: Vec<PciId> = Vec::new();
    for (_, id) in cards {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

/// The names of a vendor and a device in a `pci.ids` text (the format of the PCI ID database: vendor lines at the
/// margin, device lines after one tab, `#` comments, class lines after the vendors are not read).
pub fn pci_names(pci_ids: &str, id: &PciId) -> (Option<String>, Option<String>) {
    let vendor_key = format!("{:04x}", id.vendor);
    let device_key = format!("{:04x}", id.device);
    let mut vendor: Option<String> = None;
    let mut device: Option<String> = None;
    let mut in_vendor = false;
    for line in pci_ids.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        if line.starts_with("C ") {
            // The class list starts: no vendor or device follows.
            break;
        }
        if !line.starts_with('\t') {
            in_vendor = false;
            if let Some((key, name)) = line.split_once("  ")
                && key.eq_ignore_ascii_case(&vendor_key)
            {
                vendor = Some(name.trim().to_owned());
                in_vendor = true;
            }
        } else if in_vendor
            && let Some(rest) = line.strip_prefix('\t')
            && !rest.starts_with('\t')
            && let Some((key, name)) = rest.split_once("  ")
            && key.eq_ignore_ascii_case(&device_key)
        {
            device = Some(name.trim().to_owned());
            break;
        }
    }
    (vendor, device)
}

/// The name of a graphics device: the device name when the database has it (its bracketed marketing name when it has
/// one, with the vendor's first word in front), else the vendor and device ids.
pub fn gpu_name(pci_ids: Option<&str>, id: &PciId) -> String {
    let (vendor, device) = pci_ids.map_or((None, None), |text| pci_names(text, id));
    match (vendor, device) {
        (Some(vendor), Some(device)) => {
            let model = match (device.find('['), device.rfind(']')) {
                (Some(open), Some(close)) if open < close => device[open + 1..close].to_owned(),
                _ => device,
            };
            let brand = vendor.split_whitespace().next().unwrap_or_default();
            if brand.is_empty() || model.starts_with(brand) {
                model
            } else {
                format!("{brand} {model}")
            }
        }
        (Some(vendor), None) => format!("{vendor} ({:04x}:{:04x})", id.vendor, id.device),
        _ => format!("Graphics device {:04x}:{:04x}", id.vendor, id.device),
    }
}

/// Where the PCI ID database may be, under the root.
const PCI_IDS: [&str; 3] = [
    "/usr/share/hwdata/pci.ids",
    "/usr/share/misc/pci.ids",
    "/usr/share/pci.ids",
];

// ---------------------------------------------------------------------------------------------------------------------
// The firmware's facts (`/sys/class/dmi/id`, readable without rights) and the virtualization

/// The directory of the firmware's DMI data.
const DMI_ID: &str = "/sys/class/dmi/id";

/// A DMI field: the file's first line when it says something (the placeholders firmware makers leave in unfilled
/// fields are not something).
pub fn dmi_field(dmi: &Path, name: &str) -> Option<String> {
    let text = read_text(&dmi.join(name))?;
    let value = text.lines().next()?.trim();
    const PLACEHOLDERS: [&str; 12] = [
        "",
        "none",
        "n/a",
        "unknown",
        "default string",
        "not specified",
        "not applicable",
        "to be filled by o.e.m.",
        "to be filled by oem",
        "system product name",
        "system manufacturer",
        "system version",
    ];
    let lower = value.to_lowercase();
    (!PLACEHOLDERS.contains(&lower.as_str()) && lower != "o.e.m.").then(|| value.to_owned())
}

/// The hardware model as GNOME shows it: the vendor and the product (`Vendor Product`; the vendor is not repeated when
/// the product already starts with it), from the system's fields, else from the board's. `None` when the firmware
/// fills in neither.
pub fn hardware_model_of(dmi: &Path) -> Option<String> {
    let join = |vendor: Option<String>, product: Option<String>| match (vendor, product) {
        (Some(vendor), Some(product)) => Some(
            if product.to_lowercase().starts_with(&vendor.to_lowercase()) {
                product
            } else {
                format!("{vendor} {product}")
            },
        ),
        (None, Some(product)) => Some(product),
        _ => None,
    };
    join(dmi_field(dmi, "sys_vendor"), dmi_field(dmi, "product_name"))
        .or_else(|| join(dmi_field(dmi, "board_vendor"), dmi_field(dmi, "board_name")))
}

/// What is known about virtualization.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Virtualization {
    /// A virtual machine, by the name of its hypervisor or platform.
    Machine(String),
    /// Real hardware.
    None,
    /// It cannot be told.
    Unknown,
}

/// The hypervisors and platforms the firmware's DMI strings name: `(lower-case text in the fields, name shown)`. The
/// strings are those the hypervisors write (the table systemd's `systemd-detect-virt` documents is the same idea; it
/// is not used here: elogind systems need not have systemd).
const DMI_HYPERVISORS: [(&str, &str); 15] = [
    ("kubevirt", "KVM"),
    ("qemu", "QEMU"),
    ("vmware", "VMware"),
    ("vmw", "VMware"),
    ("innotek", "VirtualBox"),
    ("virtualbox", "VirtualBox"),
    ("xen", "Xen"),
    ("bochs", "Bochs"),
    ("parallels", "Parallels"),
    ("bhyve", "bhyve"),
    ("google compute engine", "Google Compute Engine"),
    ("amazon ec2", "Amazon EC2"),
    ("openstack", "OpenStack"),
    ("hyper-v", "Microsoft Hyper-V"),
    ("virtual machine", "Microsoft Hyper-V"),
];

/// Whether the processor reports a hypervisor: `Some` when `/proc/cpuinfo` has a `flags` line (the `hypervisor` flag
/// is set by the processor's CPUID leaf for guests), `None` when it has none (other architectures).
pub fn hypervisor_flag(cpuinfo: &str) -> Option<bool> {
    cpuinfo.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        (key.trim() == "flags").then(|| value.split_whitespace().any(|flag| flag == "hypervisor"))
    })
}

/// Detects virtualization from the DMI strings (the vendor and the product of the system, the vendor and the product
/// of the board, the vendor of the firmware), then from the processor's `hypervisor` flag (a hypervisor that names
/// itself nowhere is a virtual machine all the same), then from `/sys/hypervisor/type`.
pub fn detect_virtualization(
    dmi: &Path,
    cpuinfo: Option<&str>,
    sys_hypervisor: Option<&str>,
) -> Virtualization {
    let strings: Vec<String> = [
        "sys_vendor",
        "product_name",
        "board_vendor",
        "board_name",
        "bios_vendor",
    ]
    .iter()
    .filter_map(|name| read_text(&dmi.join(name)))
    .map(|text| text.trim().to_lowercase())
    .collect();
    for (needle, name) in DMI_HYPERVISORS {
        // A name must start a word, and a short one ("xen", "vmw") end it too, so that no product that merely contains
        // them matches.
        let found = strings.iter().any(|text| {
            text.match_indices(needle).any(|(at, _)| {
                let end = at + needle.len();
                let starts = at == 0 || !text.as_bytes()[at - 1].is_ascii_alphanumeric();
                let ends = needle.len() > 3
                    || end == text.len()
                    || !text.as_bytes()[end].is_ascii_alphanumeric();
                starts && ends
            })
        });
        if found {
            return Virtualization::Machine(name.to_owned());
        }
    }
    if let Some(kind) = sys_hypervisor
        .map(str::trim)
        .filter(|kind| !kind.is_empty())
    {
        let name = if kind.eq_ignore_ascii_case("xen") {
            "Xen".to_owned()
        } else {
            kind.to_owned()
        };
        return Virtualization::Machine(name);
    }
    match cpuinfo.and_then(hypervisor_flag) {
        Some(true) => Virtualization::Machine("Virtual machine".to_owned()),
        Some(false) => Virtualization::None,
        // Without the flag's line (another architecture) real hardware can be told only by the firmware's own
        // strings: with some of them present and none naming a hypervisor, it is real hardware.
        None if !strings.is_empty() => Virtualization::None,
        None => Virtualization::Unknown,
    }
}

/// Everything the page shows, collected once per window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    pub device_name: String,
    pub os: OsRelease,
    pub kernel: String,
    /// `64-bit` or `32-bit` by the kernel's machine type (`uname -m`), else the machine type itself.
    pub os_type: String,
    /// The vendor and the product of the machine (DMI), when the firmware says.
    pub hardware_model: Option<String>,
    /// The firmware's version (DMI `bios_version`), when it says.
    pub firmware: Option<String>,
    pub virtualization: Virtualization,
    pub processor: String,
    pub memory: String,
    pub graphics: Vec<String>,
    pub disk: String,
}

/// The hostname: `/etc/hostname`'s first line, else the kernel's node name.
pub fn hostname(services: &Services) -> String {
    read_text(&services.path("/etc/hostname"))
        .and_then(|text| {
            text.lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| {
            rustix::system::uname()
                .nodename()
                .to_string_lossy()
                .into_owned()
        })
}

/// The width of an operating system by its machine type (`uname -m`): `64-bit`, `32-bit`, or the machine type itself
/// when it is none of the usual ones.
pub fn os_type_of(machine: &str) -> String {
    let machine = machine.to_lowercase();
    let wide = machine.contains("64") || machine == "s390x" || machine == "sparc64";
    let narrow = machine == "arm"
        || machine.starts_with("armv")
        || (machine.len() == 4 && machine.starts_with('i') && machine.ends_with("86"))
        || machine == "riscv32";
    if wide {
        "64-bit".to_owned()
    } else if narrow {
        "32-bit".to_owned()
    } else {
        machine
    }
}

/// The total size of the file system holding the root directory.
pub fn disk_capacity(services: &Services) -> Option<u64> {
    let stat = rustix::fs::statvfs(services.path("/")).ok()?;
    Some(stat.f_blocks.saturating_mul(stat.f_frsize))
}

/// Collects the facts.
pub fn collect(services: &Services) -> Facts {
    let uname = rustix::system::uname();
    let os = read_text(&services.path("/etc/os-release"))
        .or_else(|| read_text(&services.path("/usr/lib/os-release")))
        .map(|text| parse_os_release(&text))
        .unwrap_or_else(|| parse_os_release(""));
    let pci = PCI_IDS
        .iter()
        .find_map(|path| read_text(&services.path(path)));
    let graphics: Vec<String> = gpu_ids(&services.path("/sys/class/drm"))
        .iter()
        .map(|id| gpu_name(pci.as_deref(), id))
        .collect();
    let dmi = services.path(DMI_ID);
    let cpuinfo = read_text(&services.path("/proc/cpuinfo"));
    let virtualization = detect_virtualization(
        &dmi,
        cpuinfo.as_deref(),
        read_text(&services.path("/sys/hypervisor/type")).as_deref(),
    );
    Facts {
        hardware_model: hardware_model_of(&dmi),
        firmware: dmi_field(&dmi, "bios_version"),
        virtualization,
        device_name: hostname(services),
        os,
        kernel: uname.release().to_string_lossy().into_owned(),
        os_type: os_type_of(&uname.machine().to_string_lossy()),
        processor: cpuinfo
            .as_deref()
            .and_then(parse_cpuinfo)
            .unwrap_or_else(|| uname.machine().to_string_lossy().into_owned()),
        memory: read_text(&services.path("/proc/meminfo"))
            .and_then(|text| parse_meminfo(&text))
            .unwrap_or_else(|| "Unknown".to_owned()),
        graphics,
        disk: disk_capacity(services).map_or_else(|| "Unknown".to_owned(), format_capacity),
    }
}

/// HyperWM's version from `j/version`'s JSON (`version`, else `tag` without its `v`).
pub fn parse_compositor_version(json: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let text = value
        .get("version")
        .and_then(serde_json::Value::as_str)
        .filter(|version| !version.is_empty())
        .or_else(|| {
            value
                .get("tag")
                .and_then(serde_json::Value::as_str)
                .map(|tag| tag.trim_start_matches('v'))
        })
        .filter(|version| !version.is_empty())?;
    Some(format!("HyperWM {text}"))
}

/// The windowing system and shell lines (fixed by the contract).
pub const WINDOWING_SYSTEM: &str = "Wayland";

/// The shell line.
pub fn shell_line() -> String {
    format!("hyper-shell {}, HyperDE", crate::VERSION)
}

// ---------------------------------------------------------------------------------------------------------------------
// The rows

/// The page's facts, collected on the first request.
fn facts(context: &Rc<PageContext>) -> Rc<Facts> {
    state_of(context, || collect(&context.services))
}

fn device_name(context: &Rc<PageContext>) -> Memo<String> {
    constant(facts(context).device_name.clone())
}

/// The operating system's name with its logo (`LOGO` of os-release, a themed icon) before it when the theme has it.
struct OperatingSystem {
    item: Item,
    text: Memo<String>,
    /// The logo and its load status.
    logo: Option<(Item, Memo<ImageStatus>)>,
}

impl Control for OperatingSystem {
    fn item(&self) -> &Item {
        &self.item
    }

    fn placement(&self) -> Placement {
        Placement::Trailing
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }

    /// The logo, while the icon theme has it (the layout report shows whether the shell's icons follow the theme).
    fn parts(&self) -> Vec<(&'static str, Item)> {
        match &self.logo {
            Some((item, status)) if status.get_untracked() == ImageStatus::Ready => {
                vec![("logo", item.clone())]
            }
            _ => Vec::new(),
        }
    }
}

fn build_operating_system(context: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    let facts = facts(context);
    let text = constant(facts.os.name.clone());
    let kit = Kit::new(context);
    let row = Row::new();
    row.spacing.set(context.style.px_now(style::SPACING_S));
    let mut logo_part = None;
    if let Some(logo) = facts.os.logo.as_deref() {
        let icon = Icon::themed(logo);
        let side = context.style.px(style::ICON_SIZE);
        {
            let (size, width, height) = (side.clone(), side.clone(), side.clone());
            icon.size.bind(move || size.get());
            icon.item.width.bind(move || width.get());
            icon.item.height.bind(move || height.get());
        }
        // The theme may not have it: nothing is drawn then, and the name stands alone.
        let status = icon.status.clone();
        icon.item
            .visible
            .bind(move || status.get() != ImageStatus::Error);
        row.add_child(&icon.item);
        logo_part = Some((icon.item.clone(), icon.status.clone()));
    }
    row.add_child(kit.text(text.clone(), TextRole::Body, false));
    Rc::new(OperatingSystem {
        item: row.item.clone(),
        text,
        logo: logo_part,
    })
}

/// An availability that holds when `present` and says `reason` when not.
fn availability(present: bool, reason: &str) -> Memo<Availability> {
    constant(if present {
        Availability::Available
    } else {
        Availability::Unavailable(reason.to_owned())
    })
}

fn or_unknown(value: &Option<String>) -> Memo<String> {
    constant(value.clone().unwrap_or_else(|| "Unknown".to_owned()))
}

fn os_build(context: &Rc<PageContext>) -> Memo<String> {
    or_unknown(&facts(context).os.build_id)
}

fn os_build_availability(context: &Rc<PageContext>) -> Memo<Availability> {
    availability(facts(context).os.build_id.is_some(), NO_OS_BUILD)
}

fn hardware_model(context: &Rc<PageContext>) -> Memo<String> {
    or_unknown(&facts(context).hardware_model)
}

fn hardware_model_availability(context: &Rc<PageContext>) -> Memo<Availability> {
    availability(facts(context).hardware_model.is_some(), NO_HARDWARE_MODEL)
}

fn firmware(context: &Rc<PageContext>) -> Memo<String> {
    or_unknown(&facts(context).firmware)
}

fn firmware_availability(context: &Rc<PageContext>) -> Memo<Availability> {
    availability(facts(context).firmware.is_some(), NO_FIRMWARE_VERSION)
}

fn virtualization(context: &Rc<PageContext>) -> Memo<String> {
    constant(match &facts(context).virtualization {
        Virtualization::Machine(name) => name.clone(),
        Virtualization::None => "None".to_owned(),
        Virtualization::Unknown => "Unknown".to_owned(),
    })
}

fn virtualization_availability(context: &Rc<PageContext>) -> Memo<Availability> {
    availability(
        facts(context).virtualization != Virtualization::Unknown,
        NO_VIRTUALIZATION,
    )
}

fn os_type(context: &Rc<PageContext>) -> Memo<String> {
    constant(facts(context).os_type.clone())
}

fn kernel(context: &Rc<PageContext>) -> Memo<String> {
    constant(facts(context).kernel.clone())
}

fn processor(context: &Rc<PageContext>) -> Memo<String> {
    constant(facts(context).processor.clone())
}

fn memory(context: &Rc<PageContext>) -> Memo<String> {
    constant(facts(context).memory.clone())
}

fn graphics(context: &Rc<PageContext>) -> Memo<String> {
    let names = &facts(context).graphics;
    constant(if names.is_empty() {
        "Unknown".to_owned()
    } else {
        names.join(", ")
    })
}

fn disk(context: &Rc<PageContext>) -> Memo<String> {
    constant(facts(context).disk.clone())
}

fn windowing_system(_: &Rc<PageContext>) -> Memo<String> {
    constant(WINDOWING_SYSTEM.to_owned())
}

/// The compositor's version, asked once per window.
fn compositor(context: &Rc<PageContext>) -> Memo<String> {
    struct Version {
        text: Prop<String>,
        asked: std::cell::Cell<bool>,
    }
    let version = state_of(context, || Version {
        text: Prop::new("Unknown".to_owned()),
        asked: std::cell::Cell::new(false),
    });
    if !version.asked.replace(true)
        && let Some(hyperwm) = context.services.hyperwm()
    {
        let (shown, ipc) = (version.text.clone(), hyperwm.ipc());
        context.services.spawn(async move {
            if let Ok(reply) = ipc.version().await
                && let Some(version) = parse_compositor_version(&reply.to_string())
            {
                shown.set(version);
            }
        });
    }
    version.text.read_only()
}

fn shell(_: &Rc<PageContext>) -> Memo<String> {
    constant(shell_line())
}

#[cfg(test)]
mod tests;
