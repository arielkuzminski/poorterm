//! Model kanału: wiadomości, oś czasu, kolejka wysyłki i stan kanału.

pub mod blocks;
pub mod channel;
pub mod message;
pub mod outbox;
pub mod timeline;

pub use channel::Channel;
pub use message::{Badges, Message, MessageState, ReplyRef};
pub use timeline::{TIMELINE_CAP, Timeline};
