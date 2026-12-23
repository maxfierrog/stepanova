//! # Filter Module
//!
//! What a program in the sandbox may ask of Linux itself: a filter of system
//! calls, as bubblewrap reads one. The sandbox shows a program little, but
//! what it runs still talks to the same kernel as all else, so the parts of
//! that which programs seldom use, and in which most ways out were found,
//! are refused: namespaces and mounts, tracing, keys, and all sockets but
//! the usual, some of which reach past the network it is kept from.

/* CONSTANTS */

/// Loads a word of what is asked; ends with an answer; and skips as many
/// steps as it is told to if the word is what it is compared to, or is not,
/// or is at least that.
const LOAD: u16 = 0x20;
const END: u16 = 0x06;
const SAME: u16 = 0x15;
const LEAST: u16 = 0x35;
/// The answers: it may, or it is not permitted.
const YES: u32 = 0x7fff_0000;
const NO: u32 = 0x0005_0001;
/// Where the call's number, the processor it is made for, and the first
/// thing it is given are.
const NUMBER: u32 = 0;
const MACHINE: u32 = 4;
const FIRST: u32 = 16;
/// Where the numbers begin of calls made another way, on Intel's.
const ODD: u32 = 0x4000_0000;
/// Unix, IPv4, IPv6 and netlink, which tells a program of its own network.
const FAMILIES: [u32; 4] = [1, 2, 10, 16];

/// This processor, as a call says it is made for one.
#[cfg(target_arch = "aarch64")]
const OURS: u32 = 0xc000_00b7;
#[cfg(target_arch = "x86_64")]
const OURS: u32 = 0xc000_003e;

/* TYPE ALIASES */

/// A step: what it does, how far it skips if so and if not, and with what.
type Step = (u16, u8, u8, u32);

/* IMPLEMENTATIONS */

/// The filter, as the system reads one.
pub(crate) fn filter() -> Vec<u8> {
    let load = |at| [(LOAD, 0, 0, at)];
    let end = |answer| [(END, 0, 0, answer)];
    let when = |is, answer| [(SAME, 0, 1, is), (END, 0, 0, answer)];
    let steps: Vec<Step> = load(MACHINE)
        .into_iter()
        .chain([(SAME, 1, 0, OURS)])
        .chain(end(NO))
        .chain(load(NUMBER))
        .chain([(LEAST, 0, 1, ODD)])
        .chain(end(NO))
        .chain(refused().flat_map(|call| when(call, NO)))
        .chain([(SAME, 1, 0, call(libc::SYS_socket))])
        .chain(end(YES))
        .chain(load(FIRST))
        .chain(
            FAMILIES
                .into_iter()
                .flat_map(|family| when(family, YES)),
        )
        .chain(end(NO))
        .collect();
    steps
        .into_iter()
        .flat_map(bytes)
        .collect()
}

/* Utilities for filter */

/// The calls no program here is permitted.
fn refused() -> impl Iterator<Item = u32> {
    [
        libc::SYS_name_to_handle_at,
        libc::SYS_open_by_handle_at,
        libc::SYS_perf_event_open,
        libc::SYS_process_vm_writev,
        libc::SYS_io_uring_register,
        libc::SYS_process_vm_readv,
        libc::SYS_kexec_file_load,
        libc::SYS_io_uring_enter,
        libc::SYS_io_uring_setup,
        libc::SYS_mount_setattr,
        libc::SYS_fanotify_init,
        libc::SYS_finit_module,
        libc::SYS_delete_module,
        libc::SYS_migrate_pages,
        libc::SYS_set_mempolicy,
        libc::SYS_quotactl_fd,
        libc::SYS_userfaultfd,
        libc::SYS_pidfd_getfd,
        libc::SYS_init_module,
        libc::SYS_request_key,
        libc::SYS_kexec_load,
        libc::SYS_move_mount,
        libc::SYS_move_pages,
        libc::SYS_pivot_root,
        libc::SYS_open_tree,
        libc::SYS_fsconfig,
        libc::SYS_quotactl,
        libc::SYS_fsmount,
        libc::SYS_add_key,
        libc::SYS_umount2,
        libc::SYS_swapoff,
        libc::SYS_unshare,
        libc::SYS_chroot,
        libc::SYS_fsopen,
        libc::SYS_fspick,
        libc::SYS_keyctl,
        libc::SYS_ptrace,
        libc::SYS_reboot,
        libc::SYS_swapon,
        libc::SYS_syslog,
        libc::SYS_mbind,
        libc::SYS_mount,
        libc::SYS_setns,
        libc::SYS_acct,
        libc::SYS_bpf,
    ]
    .into_iter()
    .map(call)
}

/// The number of a call, as a filter compares it: all are small.
fn call(number: libc::c_long) -> u32 {
    number as u32
}

fn bytes((does, so, not, with): Step) -> [u8; 8] {
    let [a, b] = does.to_ne_bytes();
    let [e, f, g, h] = with.to_ne_bytes();
    [a, b, so, not, e, f, g, h]
}
