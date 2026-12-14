//! kwant Life (autonomy/kwant-life/spec.md): kwant notices what's coming in a person's life,
//! prepares it, and the person says Looks good, Change or Not now.
//!
//! Everything here sits behind the per-space `life` switch (spec §9), which is off by default.
//! This slice (S6) only adds the playbook format and its checker: nothing in kwant calls it yet,
//! so a box behaves exactly as before. The prep runner (S7) is the first caller.

pub mod playbook;
