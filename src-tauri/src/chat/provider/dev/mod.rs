use crate::chat::ProviderId;

pub mod driver;
pub(crate) mod ingress;
pub mod provider;
pub mod registry;
pub mod traffic;
pub mod types;

#[cfg(test)]
mod tests;

pub const DEV_PROVIDER_ID: ProviderId = ProviderId::new("dev");
pub const DEV_BROADCASTER_ID_PREFIX: &str = "pepo-dev-";
pub const DEV_CHATTER_ID_PREFIX: &str = "pepo-dev-user-";

#[allow(
    unused_imports,
    reason = "re-exported extension surface for follow-up dev drivers"
)]
pub use driver::{DevChannelContext, DevChannelDriver, DevChannelSink, NoopDevChannelDriver};
pub use provider::DevChatProvider;
#[allow(
    unused_imports,
    reason = "re-exported extension surface for follow-up dev drivers"
)]
pub use registry::{default_dev_channels, DevChannelEntry};
#[allow(
    unused_imports,
    reason = "re-exported extension surface for follow-up dev drivers"
)]
pub use traffic::{SyntheticTrafficDriver, TrafficProfile};
#[allow(
    unused_imports,
    reason = "re-exported extension surface for follow-up dev drivers"
)]
pub use types::{
    DevBadgeSpec, DevChannelCapabilities, DevChannelDescriptor, DevChannelRole, DevMessageInput,
    DevStreamSpec, DevViewerIdentity,
};
