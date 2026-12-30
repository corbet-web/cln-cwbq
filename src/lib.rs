//! `cwbq`, the gate a finished web page passes before it goes online. Whoever made the page is of
//! no interest: a finished folder goes in, a report with a verdict comes out.
//!
//! [`check::check`] looks for faults ([`faults`], [`rendered`], [`scanners`]) and holds the folder
//! against the design it was built by ([`design`], [`measures`]). [`look::look`] takes the
//! pictures for what only a model or a person can judge.

pub mod browser;
pub mod check;
pub mod design;
pub mod faults;
pub mod folder;
pub mod gather;
pub mod host;
pub mod html;
pub mod judged;
pub mod look;
pub mod measures;
pub mod problem;
pub mod rendered;
pub mod report;
pub mod scanners;
pub mod server;
