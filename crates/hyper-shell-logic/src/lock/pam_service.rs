// Ported from hyper-shell (Apache-2.0):
//   Modules/Lock/pamService.js
// See LICENSES/Apache-2.0.txt.

// Which PAM service checks the password. The runtime starts PAM with a configuration directory of its own
// (pam_start_confdir), so a service's includes must lie in the same directory. A service named "hyper-shell" that the
// administrator (in /etc/pam.d) or a package (in /usr/lib/pam.d) provides comes first: it can add a fingerprint reader,
// faillock or anything else. Otherwise the shell's own service is used, which only checks the user's password with
// pam_unix and needs nothing else (Modules/Lock/pam/hyper-shell).

pub const SERVICE: &str = "hyper-shell";
pub const ADMIN_DIRECTORY: &str = "/etc/pam.d";
pub const VENDOR_DIRECTORY: &str = "/usr/lib/pam.d";

/// The PAM service and the directory its configuration is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub directory: String,
    pub service: String,
}

pub fn choose(
    admin_service_exists: bool,
    vendor_service_exists: bool,
    bundled_directory: &str,
) -> Choice {
    let directory = if admin_service_exists {
        ADMIN_DIRECTORY
    } else if vendor_service_exists {
        VENDOR_DIRECTORY
    } else {
        bundled_directory
    };
    Choice {
        directory: directory.to_string(),
        service: SERVICE.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super as pam_service;
    use super::Choice;

    #[test]
    fn pam_service() {
        let choice = |directory: &str| Choice {
            directory: directory.to_string(),
            service: "hyper-shell".to_string(),
        };
        assert_eq!(
            pam_service::choose(true, true, "/shell/pam"),
            choice("/etc/pam.d")
        );
        assert_eq!(
            pam_service::choose(false, true, "/shell/pam"),
            choice("/usr/lib/pam.d")
        );
        assert_eq!(
            pam_service::choose(false, false, "/shell/pam"),
            choice("/shell/pam")
        );
    }
}
