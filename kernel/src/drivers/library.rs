//! Device protocol state that can be verified without privileged hardware access.
pub mod acpi;
pub mod boot_file;
pub mod input;
pub mod pci_bus;
pub mod wlan;
pub mod tpm_random;
pub mod resources;
pub mod interrupt;
pub mod ahci_protocol;
pub mod hda_protocol;
pub mod intel_display_protocol;
pub mod intel_gigabit_protocol;
pub mod cdc_ecm;
pub mod ehci_protocol;
pub mod xhci_protocol;
pub mod usb_storage;
pub mod sd_protocol;
