//! Per-model protocol implementations. Callers outside this crate should go through
//! [`crate::model::ModelId`] instead of using a model module directly.

pub(crate) mod combined;
pub mod mag271kpd7;
pub mod mag322urd16;
pub mod mag401qr20;
pub mod meg_x;
pub mod mpg271qr_qd_oled_x50;
pub mod mpg322ur_qd_oled_x24;
pub mod mpg341cqr_qd_oled_x36;
pub mod mpgoled322urdy24;
