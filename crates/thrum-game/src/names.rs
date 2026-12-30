//! The names of types and functions, as a game writes them.
//!
//! The compiler spells an item out with the crate that defines it, and the engine's is
//! `thrum_game`. A game reaches it as `thrum`. These names are more than text for a person: a
//! save, a recording and the digest of a world hold them. So the engine's own items are always
//! `thrum`'s, whichever crate they are in.

use std::borrow::Cow;

/// How the compiler spells the engine's own crate, and what a game calls it.
const OWN: &str = "thrum_game::";
const REACHED: &str = "thrum::";

/// A borrowed key for engine-internal registrations. Before writing it to a
/// file, a digest or a person, use [`presented`]. This borrows only a compiler
/// literal and holds nothing after the registration is gone.
pub(crate) fn registered<T: ?Sized>() -> &'static str {
    std::any::type_name::<T>()
}

/// The name of a type or function as the game sees it.
pub(crate) fn type_name<T: ?Sized>() -> Cow<'static, str> {
    presented(registered::<T>())
}

/// A type's own name, without the modules it is in.
pub(crate) fn short(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

pub(crate) fn engine(name: &str) -> bool {
    name.starts_with(OWN) || name.starts_with(REACHED)
}

/// A declaration's original module is part of early recordings, even
/// when its type appears inside another type. Keep both paths qualified
/// as a game spells them. The type's schema has its own explicit origin.
const MOVED: &[(&str, &str)] = &[
    (
        "thrum::game::save::capture::Captured",
        "thrum::game::definition::capture::Captured",
    ),
    (
        "thrum::game::save::capture::Capture",
        "thrum::game::definition::capture::Capture",
    ),
    (
        "thrum::definition::noises::Noises3d",
        "thrum::walkers3d::senses::Noises3d",
    ),
    (
        "thrum::definition::noises::entry::Noise",
        "thrum::walkers3d::senses::Noise",
    ),
    (
        "thrum::execution::hit_stop::HitStop",
        "thrum::scene::hit_stop::HitStop",
    ),
    (
        "thrum::execution::hit_stop::StillRequests",
        "thrum::scene::hit_stop::StillRequests",
    ),
    (
        "thrum::execution::phase::Phase",
        "thrum::scene::phase::Phase",
    ),
    (
        "thrum::execution::phase::PhaseMut",
        "thrum::scene::phase::PhaseMut",
    ),
    (
        "thrum::execution::phase::PhaseRequests",
        "thrum::scene::phase::PhaseRequests",
    ),
    (
        "thrum::execution::phase::SceneRequests",
        "thrum::scene::phase::SceneRequests",
    ),
    (
        "thrum::execution::phase::Scenes",
        "thrum::scene::phase::Scenes",
    ),
    (
        "thrum::execution::scene::players::PlayerLine",
        "thrum::scene::players::PlayerLine",
    ),
    (
        "thrum::execution::scene::players::PlayerSpawn",
        "thrum::scene::players::PlayerSpawn",
    ),
    (
        "thrum::game::host::scene::PhaseBlock",
        "thrum::scene::PhaseBlock",
    ),
    (
        "thrum::game::host::scene::PhaseDuration",
        "thrum::scene::PhaseDuration",
    ),
    ("thrum::game::host::scene::Scene", "thrum::scene::Scene"),
    (
        "thrum::game::host::scene::SceneCamera",
        "thrum::scene::SceneCamera",
    ),
    (
        "thrum::game::host::scene::SceneDescription",
        "thrum::scene::SceneDescription",
    ),
    ("thrum::execution::Condition", "thrum::rule::Condition"),
    (
        "thrum::execution::ConfiguredRules",
        "thrum::rule::ConfiguredRules",
    ),
    ("thrum::execution::Deal", "thrum::input::offer::Deal"),
    ("thrum::execution::Deals", "thrum::input::offer::Deals"),
    ("thrum::execution::Invocation", "thrum::rule::Invocation"),
    (
        "thrum::execution::ReadFunction",
        "thrum::rule::ReadFunction",
    ),
    ("thrum::execution::Rule", "thrum::rule::Rule"),
    (
        "thrum::execution::RuleFunction",
        "thrum::rule::RuleFunction",
    ),
    ("thrum::execution::Rules", "thrum::rule::Rules"),
    (
        "thrum::execution::ScheduledFunction",
        "thrum::rule::ScheduledFunction",
    ),
    ("thrum::execution::Scheduling", "thrum::rule::Scheduling"),
    (
        "thrum::execution::callbacks::Duration",
        "thrum::scene::Duration",
    ),
    (
        "thrum::execution::callbacks::SpawnCallback",
        "thrum::scene::SpawnCallback",
    ),
    (
        "thrum::execution::input::BotInputWrites",
        "thrum::input::BotInputWrites",
    ),
    (
        "thrum::execution::input::BotInputs",
        "thrum::input::BotInputs",
    ),
    (
        "thrum::execution::input::InputRead",
        "thrum::input::InputRead",
    ),
    ("thrum::execution::input::Inputs", "thrum::input::Inputs"),
    (
        "thrum::execution::levels::LevelLoan",
        "thrum::rule::levels::LevelLoan",
    ),
    (
        "thrum::execution::levels::deep::Level3dLoan",
        "thrum::rule::levels::deep::Level3dLoan",
    ),
    (
        "thrum::execution::params::Context",
        "thrum::rule::params::Context",
    ),
    (
        "thrum::execution::params::ControlArgument",
        "thrum::rule::params::ControlArgument",
    ),
    (
        "thrum::execution::params::ControlEdit",
        "thrum::rule::params::ControlEdit",
    ),
    (
        "thrum::execution::params::Emit",
        "thrum::rule::params::Emit",
    ),
    (
        "thrum::execution::params::Events",
        "thrum::rule::params::Events",
    ),
    (
        "thrum::execution::params::Param",
        "thrum::rule::params::Param",
    ),
    (
        "thrum::execution::params::ParameterList",
        "thrum::rule::params::ParameterList",
    ),
    (
        "thrum::execution::params::Random",
        "thrum::rule::params::Random",
    ),
    (
        "thrum::execution::params::ReadContext",
        "thrum::rule::params::ReadContext",
    ),
    (
        "thrum::execution::params::ReadOnly",
        "thrum::rule::params::ReadOnly",
    ),
    ("thrum::execution::params::Res", "thrum::rule::params::Res"),
    (
        "thrum::execution::params::ResMut",
        "thrum::rule::params::ResMut",
    ),
    (
        "thrum::execution::params::StepWork",
        "thrum::rule::params::StepWork",
    ),
    (
        "thrum::execution::query::Disabled",
        "thrum::rule::query::Disabled",
    ),
    (
        "thrum::execution::query::Editing",
        "thrum::rule::query::Editing",
    ),
    ("thrum::execution::query::Iter", "thrum::rule::query::Iter"),
    (
        "thrum::execution::query::IterMut",
        "thrum::rule::query::IterMut",
    ),
    (
        "thrum::execution::query::Matched",
        "thrum::rule::query::Matched",
    ),
    (
        "thrum::execution::query::Mutable",
        "thrum::rule::query::Mutable",
    ),
    (
        "thrum::execution::query::PageRows",
        "thrum::rule::query::PageRows",
    ),
    (
        "thrum::execution::query::Query",
        "thrum::rule::query::Query",
    ),
    (
        "thrum::execution::query::ReadProjection",
        "thrum::rule::query::ReadProjection",
    ),
    ("thrum::execution::query::Rows", "thrum::rule::query::Rows"),
    (
        "thrum::execution::query::RuleProjection",
        "thrum::rule::query::RuleProjection",
    ),
    (
        "thrum::execution::query::RuleReadProjection",
        "thrum::rule::query::RuleReadProjection",
    ),
    (
        "thrum::execution::query::SamplePoses",
        "thrum::rule::query::SamplePoses",
    ),
    (
        "thrum::execution::query::Single",
        "thrum::rule::query::Single",
    ),
    ("thrum::execution::query::With", "thrum::rule::query::With"),
    (
        "thrum::execution::query::WithDisabled",
        "thrum::rule::query::WithDisabled",
    ),
    (
        "thrum::execution::query::Without",
        "thrum::rule::query::Without",
    ),
    (
        "thrum::execution::query::WriteColumn",
        "thrum::rule::query::WriteColumn",
    ),
    (
        "thrum::execution::query::projection::Data",
        "thrum::rule::query::sealed::Data",
    ),
    (
        "thrum::execution::query::projection::Filter",
        "thrum::rule::query::Filter",
    ),
    (
        "thrum::execution::query::projection::Members",
        "thrum::rule::query::Members",
    ),
    (
        "thrum::execution::query::projection::QueryData",
        "thrum::rule::query::QueryData",
    ),
    (
        "thrum::execution::query::projection::Row",
        "thrum::rule::query::Row",
    ),
    (
        "thrum::execution::query::projection::Select",
        "thrum::rule::query::sealed::Filter",
    ),
    (
        "thrum::execution::tiles::GlyphSpawn",
        "thrum::level::tiles::GlyphSpawn",
    ),
    (
        "thrum::execution::tiles::MatchGlyph",
        "thrum::level::tiles::MatchGlyph",
    ),
    (
        "thrum::execution::tiles::TileSpawn",
        "thrum::level::tiles::TileSpawn",
    ),
    (
        "thrum::execution::tiles::Tileset",
        "thrum::level::tiles::Tileset",
    ),
    (
        "thrum::execution::workers::Workers",
        "thrum::rule::workers::Workers",
    ),
    (
        "thrum::sound::track::MusicAsset",
        "thrum::sound::MusicAsset",
    ),
    (
        "thrum::sound::track::MusicLayer",
        "thrum::sound::MusicLayer",
    ),
    (
        "thrum::sound::voice::PlayedSound",
        "thrum::sound::PlayedSound",
    ),
    ("thrum::sound::argument::Audio", "thrum::sound::Audio"),
    (
        "thrum::sound::argument::PlaySound",
        "thrum::sound::PlaySound",
    ),
    (
        "thrum::sound::argument::ShownSound",
        "thrum::sound::ShownSound",
    ),
    (
        "thrum::walkers3d::actor::orders::Order",
        "thrum::walkers3d::orders::Order",
    ),
    (
        "thrum::walkers3d::actor::orders::Leg",
        "thrum::walkers3d::orders::Leg",
    ),
    (
        "thrum::walkers3d::actor::orders::Mind",
        "thrum::walkers3d::orders::Mind",
    ),
    (
        "thrum::walkers3d::actor::doors::Does",
        "thrum::walkers3d::doors::Does",
    ),
    (
        "thrum::walkers3d::actor::doors::Hand",
        "thrum::walkers3d::doors::Hand",
    ),
    (
        "thrum::physics3d::contacts::PhysicsContacts3d",
        "thrum::physics3d::PhysicsContacts3d",
    ),
    (
        "thrum::physics3d::joints::drive::Joints",
        "thrum::physics3d::joints::Joints",
    ),
    (
        "thrum::walkers3d::actor::Walker3d",
        "thrum::walkers3d::Walker3d",
    ),
    ("thrum::walkers3d::actor::Going", "thrum::walkers3d::Going"),
    (
        "thrum::walkers3d::target::Goal3d",
        "thrum::walkers3d::Goal3d",
    ),
    (
        "thrum::walkers3d::target::Noticed3d",
        "thrum::walkers3d::senses::Noticed3d",
    ),
    ("thrum::definition::door::Goes", "thrum::doors3d::Goes"),
    ("thrum::definition::door::Asked", "thrum::doors3d::Asked"),
    (
        "thrum::definition::door::Doorway",
        "thrum::doors3d::Doorway",
    ),
    ("thrum::definition::door::Door3d", "thrum::doors3d::Door3d"),
    (
        "thrum::definition::door::DoorUsed3d",
        "thrum::doors3d::DoorUsed3d",
    ),
    (
        "thrum::definition::door::DoorUse",
        "thrum::doors3d::DoorUse",
    ),
    (
        "thrum::simulation::doors3d::hand::Doors3d",
        "thrum::doors3d::hand::Doors3d",
    ),
    (
        "thrum::simulation::doors3d::leaf::Doorposts",
        "thrum::doors3d::leaf::Doorposts",
    ),
    ("thrum::simulation::doors3d::step", "thrum::doors3d::step"),
    ("thrum::physics::body::Body2d", "thrum::physics::Body2d"),
    ("thrum::physics3d::body::Body3d", "thrum::physics3d::Body3d"),
    (
        "thrum::physics::motion::Seat",
        "thrum::physics::rigid::Seat",
    ),
    (
        "thrum::definition::steps::flat::ContactKind",
        "thrum::physics::ContactKind",
    ),
    (
        "thrum::definition::steps::flat::Contact2d",
        "thrum::physics::Contact2d",
    ),
    (
        "thrum::definition::steps::flat::Physics2d",
        "thrum::physics::Physics2d",
    ),
    (
        "thrum::definition::steps::spatial::Physics3d",
        "thrum::physics3d::Physics3d",
    ),
    (
        "thrum::definition::steps::spatial::Contact3d",
        "thrum::physics3d::Contact3d",
    ),
    (
        "thrum::definition::steps::spatial::Walkers3d",
        "thrum::walkers3d::Walkers3d",
    ),
    (
        "thrum::definition::steps::spatial::Hung",
        "thrum::doors3d::leaf::Hung",
    ),
    (
        "thrum::game::screen::lobby::picture",
        "thrum::game::multiplayer::lobby::picture",
    ),
    (
        "thrum::game::host::lobby::StandardLobby",
        "thrum::game::multiplayer::lobby::StandardLobby",
    ),
    (
        "thrum::game::host::lobby::setup::HostPanel",
        "thrum::game::multiplayer::lobby::setup::HostPanel",
    ),
    (
        "thrum::definition::spot::Spot3d",
        "thrum::frame::spot::Spot3d",
    ),
    (
        "thrum::definition::theme::Theme",
        "thrum::frame::ui::theme::Theme",
    ),
    (
        "thrum::definition::theme::Skin",
        "thrum::frame::ui::style::Skin",
    ),
    (
        "thrum::definition::pose::Pose2d",
        "thrum::frame::pose::Pose2d",
    ),
    (
        "thrum::definition::pose::Pose3d",
        "thrum::frame::pose::Pose3d",
    ),
    (
        "thrum::game::definition::players::LocalPlayers",
        "thrum::game::seating::LocalPlayers",
    ),
    (
        "thrum::game::definition::match_rules::Multiplayer",
        "thrum::game::multiplayer::Multiplayer",
    ),
    (
        "thrum::game::definition::match_rules::Pausing",
        "thrum::game::multiplayer::Pausing",
    ),
    (
        "thrum::rule::access::EntityWrites",
        "thrum::entity::Changes",
    ),
    (
        "thrum::rule::access::LevelWrites",
        "thrum::level::LevelEdits",
    ),
    (
        "thrum::rule::access::Level3dWrites",
        "thrum::level3d::Level3dEdits",
    ),
    (
        "thrum::definition::callbacks::Duration",
        "thrum::scene::Duration",
    ),
    (
        "thrum::definition::callbacks::SpawnCallback",
        "thrum::scene::SpawnCallback",
    ),
    (
        "thrum::definition::rain::RainOn",
        "thrum::sound::rain::RainOn",
    ),
    (
        "thrum::level::identity::LevelPiece",
        "thrum::level::LevelPiece",
    ),
    (
        "thrum::level::placement::Placed",
        "thrum::level::tiles::Placed",
    ),
    (
        "thrum::content::check::FieldCheck",
        "thrum::content::fields::FieldCheck",
    ),
    (
        "thrum::content::input::ContentField",
        "thrum::content::fields::ContentField",
    ),
    (
        "thrum::content::input::written",
        "thrum::content::fields::written",
    ),
    (
        "thrum::content::catalog::Catalog",
        "thrum::content::Catalog",
    ),
    (
        "thrum::ids::content::IdDeclaration",
        "thrum::content::IdDeclaration",
    ),
    (
        "thrum::frame::events::EventCursor",
        "thrum::frame::EventCursor",
    ),
    (
        "thrum::frame::events::FrameEvents",
        "thrum::frame::FrameEvents",
    ),
    ("thrum::definition::view::Split", "thrum::frame::Split"),
    ("thrum::definition::view::Need", "thrum::frame::Need"),
    ("thrum::frame::clock::Frame", "thrum::frame::Frame"),
    ("thrum::definition::save::Slot", "thrum::save::Slot"),
    (
        "thrum::definition::save::SaveCheck",
        "thrum::save::SaveCheck",
    ),
    (
        "thrum::definition::save::SaveHeader",
        "thrum::save::SaveHeader",
    ),
    ("thrum::definition::save::Loaded", "thrum::save::Loaded"),
    (
        "thrum::definition::save::SaveStatus",
        "thrum::save::SaveStatus",
    ),
    (
        "thrum::definition::respawn::Respawn",
        "thrum::save::kept::Respawn",
    ),
    ("thrum::frame::saves::Saves", "thrum::save::params::Saves"),
    ("thrum::level::tilemap::Mark", "thrum::level::tiles::Mark"),
    (
        "thrum::level::tilemap::Tilemap",
        "thrum::level::tiles::Tilemap",
    ),
    (
        "thrum::definition::lobby::LobbyCheckpoint",
        "thrum::game::multiplayer::lobby::checkpoint::LobbyCheckpoint",
    ),
    (
        "thrum::definition::profile::Intake",
        "thrum::game::save::profile::Intake",
    ),
    (
        "thrum::definition::profile::Partial",
        "thrum::game::save::profile::Partial",
    ),
    (
        "thrum::input::device::FirstLook",
        "thrum::frame::input::FirstLook",
    ),
    (
        "thrum::input::device::ViewTurn",
        "thrum::frame::input::ViewTurn",
    ),
    (
        "thrum::input::device::LiveLook",
        "thrum::frame::aim::LiveLook",
    ),
    (
        "thrum::frame::pad::state::PadState",
        "thrum::frame::pad::PadState",
    ),
    (
        "thrum::input::remap::LookSetting",
        "thrum::frame::pad::LookSetting",
    ),
    ("thrum::input::remap::Remap", "thrum::frame::pad::Remap"),
    ("thrum::input::pad::Pad", "thrum::frame::pad::Pad"),
    ("thrum::input::pad::PadId", "thrum::frame::pad::PadId"),
    (
        "thrum::input::pad::PadReading",
        "thrum::frame::pad::PadReading",
    ),
    ("thrum::input::pad::Binding", "thrum::frame::pad::Binding"),
    (
        "thrum::input::pad::PadIntent",
        "thrum::frame::pad::PadIntent",
    ),
    (
        "thrum::input::pad::RumblePulse",
        "thrum::frame::pad::RumblePulse",
    ),
    ("thrum::input::keys::Key", "thrum::frame::input::Key"),
    (
        "thrum::definition::light::Light2d",
        "thrum::frame::light::Light2d",
    ),
    (
        "thrum::definition::light::Lighting2d",
        "thrum::frame::light::Lighting2d",
    ),
    (
        "thrum::definition::light::Light3d",
        "thrum::frame::light3d::Light3d",
    ),
    (
        "thrum::definition::monitor::View3d",
        "thrum::frame::camera3d::View3d",
    ),
    (
        "thrum::definition::camera::Camera2d",
        "thrum::frame::camera::Camera2d",
    ),
    (
        "thrum::definition::camera::Fit",
        "thrum::frame::camera::Fit",
    ),
    (
        "thrum::definition::camera::View",
        "thrum::frame::camera::View",
    ),
    (
        "thrum::definition::camera::Target",
        "thrum::frame::camera::Target",
    ),
    ("thrum::definition::camera::Us", "thrum::frame::camera::Us"),
    (
        "thrum::definition::camera::Shake",
        "thrum::frame::camera::Shake",
    ),
    (
        "thrum::definition::camera::Followed",
        "thrum::frame::camera::Followed",
    ),
    (
        "thrum::definition::camera::RigSnapshot",
        "thrum::frame::camera::RigSnapshot",
    ),
    (
        "thrum::definition::camera::Ease",
        "thrum::frame::camera::Ease",
    ),
    ("thrum::definition::lens::Lens", "thrum::frame::lens::Lens"),
    (
        "thrum::definition::lens::Flash",
        "thrum::frame::lens::Flash",
    ),
    (
        "thrum::definition::grade::Grade",
        "thrum::frame::grade::Grade",
    ),
    (
        "thrum::definition::grade::Ease",
        "thrum::frame::grade::Ease",
    ),
    (
        "thrum::definition::sky::Ground",
        "thrum::frame::sky::Ground",
    ),
    (
        "thrum::definition::sky::GroundShape",
        "thrum::frame::sky::GroundShape",
    ),
    ("thrum::definition::sky::Sky", "thrum::frame::sky::Sky"),
    ("thrum::definition::sky::Below", "thrum::frame::sky::Below"),
    (
        "thrum::definition::rendering::Look",
        "thrum::frame::rendering::Look",
    ),
    (
        "thrum::definition::rendering::Edges",
        "thrum::frame::rendering::Edges",
    ),
    (
        "thrum::definition::rendering::Contact",
        "thrum::frame::rendering::Contact",
    ),
    (
        "thrum::definition::rendering::WaterDetail",
        "thrum::frame::rendering::WaterDetail",
    ),
    (
        "thrum::definition::rendering::WeatherDetail",
        "thrum::frame::rendering::WeatherDetail",
    ),
    (
        "thrum::definition::rendering::GivesWay",
        "thrum::frame::rendering::GivesWay",
    ),
    (
        "thrum::level3d::asset::LevelAsset",
        "thrum::level3d::file::LevelAsset",
    ),
    (
        "thrum::input::bindings::ActionMap",
        "thrum::frame::actions::ActionMap",
    ),
    (
        "thrum::input::bindings::Device",
        "thrum::frame::pad::Device",
    ),
    (
        "thrum::input::bindings::FieldBinding",
        "thrum::frame::pad::FieldBinding",
    ),
    (
        "thrum::input::bindings::TouchBinding",
        "thrum::frame::touch::TouchBinding",
    ),
    (
        "thrum::input::bindings::InputContext",
        "thrum::frame::input::InputContext",
    ),
    (
        "thrum::input::device::DeviceInput",
        "thrum::frame::input::DeviceInput",
    ),
    ("thrum::input::device::Field", "thrum::frame::input::Field"),
    (
        "thrum::input::device::ScreenActions",
        "thrum::frame::input::ScreenActions",
    ),
    (
        "thrum::input::device::BoundField",
        "thrum::frame::input::BoundField",
    ),
    ("thrum::input::device::Look", "thrum::frame::input::Look"),
    ("thrum::input::orders::PauseAsk", "thrum::runtime::PauseAsk"),
    (
        "thrum::input::orders::PauseRequest",
        "thrum::runtime::PauseRequest",
    ),
    (
        "thrum::input::orders::DevEdit",
        "thrum::game::recording::DevEdit",
    ),
    (
        "thrum::input::orders::RestorePiece",
        "thrum::game::save::Piece",
    ),
    (
        "thrum::input::profile::Input",
        "thrum::game::save::profile::Input",
    ),
    (
        "thrum::input::profile::Piece",
        "thrum::game::save::profile::Piece",
    ),
    ("thrum::rule::Deal", "thrum::input::offer::Deal"),
    ("thrum::rule::Deals", "thrum::input::offer::Deals"),
    ("thrum::rule::input::Inputs", "thrum::input::Inputs"),
    ("thrum::rule::input::InputRead", "thrum::input::InputRead"),
    ("thrum::rule::input::BotInputs", "thrum::input::BotInputs"),
    (
        "thrum::rule::input::BotInputWrites",
        "thrum::input::BotInputWrites",
    ),
    (
        "thrum::input::packet::Admission",
        "thrum::input::frame::Admission",
    ),
    (
        "thrum::input::packet::Cursor",
        "thrum::input::frame::Cursor",
    ),
    ("thrum::input::actions::Actions", "thrum::input::Actions"),
    (
        "thrum::input::actions::LocalActions",
        "thrum::input::LocalActions",
    ),
    (
        "thrum::definition::model::Model",
        "thrum::frame::model::Model",
    ),
    (
        "thrum::definition::model::Solid",
        "thrum::frame::model::Solid",
    ),
    (
        "thrum::definition::model::shape::Form",
        "thrum::frame::model::shape::Form",
    ),
    (
        "thrum::definition::model::shape::Asked",
        "thrum::frame::model::shape::Asked",
    ),
    (
        "thrum::definition::model::shape::Shape",
        "thrum::frame::model::shape::Shape",
    ),
    (
        "thrum::definition::model::shape::Made",
        "thrum::frame::model::shape::Made",
    ),
    (
        "thrum::definition::model::shape::Stance",
        "thrum::frame::model::shape::Stance",
    ),
    (
        "thrum::definition::model::shape::build::Section",
        "thrum::frame::model::shape::build::Section",
    ),
    (
        "thrum::definition::model::shape::build::Turned",
        "thrum::frame::model::shape::build::Turned",
    ),
    (
        "thrum::definition::model::shape::build::Built",
        "thrum::frame::model::shape::build::Built",
    ),
    (
        "thrum::definition::model::shape::construct::Cut",
        "thrum::frame::model::shape::Cut",
    ),
    (
        "thrum::definition::model::shape::construct::SurfaceCuts",
        "thrum::frame::model::shape::SurfaceCuts",
    ),
    (
        "thrum::definition::material::Material",
        "thrum::frame::model::Material",
    ),
    (
        "thrum::definition::material::Laid",
        "thrum::frame::model::surface::Laid",
    ),
    (
        "thrum::definition::material::Cover",
        "thrum::frame::model::surface::Cover",
    ),
    (
        "thrum::definition::material::Pattern",
        "thrum::frame::model::surface::Pattern",
    ),
    (
        "thrum::definition::material::Under",
        "thrum::frame::model::surface::Under",
    ),
    (
        "thrum::definition::material::shade::Shade",
        "thrum::frame::model::shade::Shade",
    ),
    (
        "thrum::definition::material::shade::Given",
        "thrum::frame::model::shade::Given",
    ),
    (
        "thrum::definition::shader::ShaderAsset",
        "thrum::scene::ShaderAsset",
    ),
    (
        "thrum::definition::shader::ShaderInput",
        "thrum::frame::shader::ShaderInput",
    ),
    (
        "thrum::definition::shader::ShaderInputs",
        "thrum::frame::shader::ShaderInputs",
    ),
    (
        "thrum::definition::shader::ShaderEntry",
        "thrum::frame::shader::ShaderEntry",
    ),
    (
        "thrum::definition::picture::SpriteAsset",
        "thrum::frame::look::SpriteAsset",
    ),
    (
        "thrum::definition::picture::ClipAsset",
        "thrum::frame::look::ClipAsset",
    ),
    (
        "thrum::definition::picture::TileAsset",
        "thrum::frame::look::TileAsset",
    ),
    (
        "thrum::definition::picture::TilesAsset",
        "thrum::frame::look::TilesAsset",
    ),
    (
        "thrum::definition::picture::EffectAsset",
        "thrum::frame::look::EffectAsset",
    ),
    (
        "thrum::definition::picture::SoundAsset",
        "thrum::frame::look::SoundAsset",
    ),
    (
        "thrum::definition::picture::Color",
        "thrum::frame::look::Color",
    ),
    (
        "thrum::definition::picture::Sprite",
        "thrum::frame::look::Sprite",
    ),
    (
        "thrum::definition::picture::Shape2d",
        "thrum::frame::look::Shape2d",
    ),
    (
        "thrum::definition::picture::Shape",
        "thrum::frame::look::Shape",
    ),
    (
        "thrum::definition::clip::Name",
        "thrum::frame::model::asset::Name",
    ),
    (
        "thrum::definition::clip::ModelClip",
        "thrum::frame::model::asset::ModelClip",
    ),
    (
        "thrum::definition::clip::Play",
        "thrum::frame::model::asset::Play",
    ),
    (
        "thrum::definition::clip::Moment",
        "thrum::frame::model::asset::Moment",
    ),
    (
        "thrum::definition::clip::Playing",
        "thrum::frame::model::asset::Playing",
    ),
    (
        "thrum::definition::clip::PlayedPose",
        "thrum::frame::model::asset::PlayedPose",
    ),
    (
        "thrum::definition::clip::Acting",
        "thrum::frame::model::asset::Acting",
    ),
    (
        "thrum::definition::clip::Played",
        "thrum::frame::model::asset::Played",
    ),
    (
        "thrum::definition::clip::geometry::ModelAsset",
        "thrum::frame::model::asset::ModelAsset",
    ),
    ("thrum::observation::Place", "thrum::sketch::Place"),
    (
        "thrum::frame::model::asset::geometry::ModelAsset",
        "thrum::frame::model::asset::ModelAsset",
    ),
    ("thrum::ids::entity::Entity", "thrum::entity::Entity"),
    ("thrum::player::identity::Player", "thrum::player::Player"),
    ("thrum::number::Rect", "thrum::space::Rect"),
    (
        "thrum::transform::Quaternion",
        "thrum::transform::rotation::Quaternion",
    ),
    (
        "thrum::space::path::edit::Moving2d",
        "thrum::transform::Moving2d",
    ),
    (
        "thrum::space::path::edit::Moving3d",
        "thrum::transform::Moving3d",
    ),
    (
        "thrum::space::filter::Layers",
        "thrum::space::query::Layers",
    ),
    ("thrum::space::material::Feel", "thrum::solid_layer::Feel"),
    (
        "thrum::space::material::SolidLayer",
        "thrum::solid_layer::SolidLayer",
    ),
    ("thrum::space::layer::Layer", "thrum::space::Layer"),
    ("thrum::space::collider::Geometry", "thrum::space::Geometry"),
    (
        "thrum::space::collider::Collider2d",
        "thrum::space::Collider2d",
    ),
    ("thrum::space::collider::CellSize", "thrum::space::CellSize"),
];

/// Apply relocations at complete path boundaries. A move of Entity does
/// not change EntityRef or an unrelated crate's path ending in thrum.
fn presented_parts(text: &str, mut emit: impl FnMut(&str, &str)) -> &str {
    let ident = |letter: char| letter == '_' || letter.is_alphanumeric();
    let mut from = 0;
    // Visit each crate prefix once. A large table should cost nothing for
    // names from the game and only a prefix comparison for each possible move.
    for (start, _) in text.match_indices("thrum") {
        let source = &text[start..];
        let (path, mut replacement) = if let Some(path) = source.strip_prefix(OWN) {
            (path, Some((REACHED, start + OWN.len())))
        } else if let Some(path) = source.strip_prefix(REACHED) {
            (path, None)
        } else {
            continue;
        };
        let before = &text[..start];
        let before = before.strip_suffix("::").unwrap_or(before);
        if !before.chars().next_back().is_some_and(ident) {
            for &(current, original) in MOVED {
                let item = &current[REACHED.len()..];
                if let Some(after) = path.strip_prefix(item)
                    && !after.starts_with(ident)
                {
                    replacement = Some((original, text.len() - after.len()));
                    break;
                }
            }
        }
        if let Some((name, end)) = replacement {
            emit(&text[from..start], name);
            from = end;
        }
    }
    &text[from..]
}

pub(crate) fn presented(text: &str) -> Cow<'_, str> {
    let mut shown = String::new();
    let tail = presented_parts(text, |prefix, name| {
        if shown.is_empty() {
            shown.reserve(text.len());
        }
        shown.push_str(prefix);
        shown.push_str(name);
    });
    if shown.is_empty() {
        return Cow::Borrowed(text);
    }
    shown.push_str(tail);
    Cow::Owned(shown)
}

/// Compare an action's compiler spelling with a saved key without making a temporary string.
#[cfg(any(test, all(target_arch = "wasm32", thrum_ui)))]
pub(crate) fn presented_as(text: &str, saved: &str) -> bool {
    let mut left = Some(saved);
    let tail = presented_parts(text, |prefix, name| {
        left = left.and_then(|s| s.strip_prefix(prefix)?.strip_prefix(name));
    });
    left == Some(tail)
}

/// The first inline geometry module briefly appeared in recorded generic
/// command names. Read those as well as the original and current spelling.
pub(crate) fn recorded_as(registered: &str, recorded: &str) -> bool {
    let name = presented(registered);
    name == recorded
        || (recorded.contains("thrum::frame::model::asset::geometry::ModelAsset")
            && name == presented(recorded))
}

/// Text that may name the engine's own items, with the names a game gives them.
pub(crate) fn as_reached(text: String) -> String {
    match presented(&text) {
        Cow::Borrowed(_) => text,
        Cow::Owned(shown) => shown,
    }
}

/// Engine derives pin the original module for old schemas. An exact stream
/// name must agree with it, including as an argument to a generic game item.
pub(crate) const fn keeps_origin(registered: &str, origin: &str) -> bool {
    const fn equal(a: &[u8], b: &[u8]) -> bool {
        if a.len() != b.len() {
            return false;
        }
        let mut i = 0;
        while i < a.len() {
            if a[i] != b[i] {
                return false;
            }
            i += 1;
        }
        true
    }
    let (_, current) = reached(registered);
    let mut i = 0;
    while i < MOVED.len() {
        let (here, then) = MOVED[i];
        if equal(current, here.as_bytes().split_at(REACHED.len()).1) {
            return equal(origin.as_bytes(), then.as_bytes().split_at(REACHED.len()).1);
        }
        i += 1;
    }
    equal(current, origin.as_bytes())
}

/// What a game calls an item that `text` starts with, in two parts to be read one after the other.
pub(crate) const fn reached(text: &str) -> (&[u8], &[u8]) {
    let (text, own) = (text.as_bytes(), OWN.as_bytes());
    let mut index = 0;
    while index < own.len() {
        if index == text.len() || text[index] != own[index] {
            return (&[], text);
        }
        index += 1;
    }
    (REACHED.as_bytes(), text.split_at(own.len()).1)
}

#[cfg(test)]
mod tests {
    use super::{as_reached, engine, presented, reached, registered, type_name};
    use crate::{Data, Entity};

    #[test]
    fn the_engines_items_have_the_names_a_game_gives_them() {
        assert_eq!(type_name::<u8>(), "u8");
        assert_eq!(type_name::<crate::sketch::Place>(), "thrum::sketch::Place");
        let key = registered::<Vec<Entity>>();
        let named = type_name::<Vec<Entity>>();
        assert!(named.starts_with("alloc::vec::Vec<thrum::"), "{named}");
        assert_eq!(key.as_ptr(), registered::<Vec<Entity>>().as_ptr());
        assert_eq!(named, presented(key));
        assert!(matches!(
            type_name::<u8>(),
            std::borrow::Cow::Borrowed("u8")
        ));
        assert!(engine(registered::<Entity>()));
        assert!(engine("thrum::Transform2d"));
        assert!(!engine(key));

        assert_eq!(as_reached(type_name::<u8>().into()), "u8");
        assert_eq!(as_reached(Entity::SCHEMA.into()).find("thrum::"), Some(0));
        assert_eq!(
            reached("thrum_game::Angle"),
            (&b"thrum::"[..], &b"Angle"[..])
        );
        assert_eq!(reached("thrum_game"), (&b""[..], &b"thrum_game"[..]));
    }

    #[test]
    fn the_registered_player_and_bounds_keep_their_original_stream_names() {
        assert_eq!(type_name::<crate::Player>(), "thrum::player::Player");
        assert_eq!(type_name::<crate::Rect>(), "thrum::space::Rect");
        assert_eq!(type_name::<crate::Layers>(), "thrum::space::query::Layers");
    }

    #[test]
    fn level_materials_keep_their_nested_stream_names() {
        type Tile = (Option<crate::SolidLayer>, [crate::space::material::Feel; 2]);
        assert_eq!(
            type_name::<Tile>(),
            "(core::option::Option<thrum::solid_layer::SolidLayer>, [thrum::solid_layer::Feel; 2])"
        );
    }

    #[test]
    fn input_views_and_recorded_orders_keep_their_nested_names() {
        use crate::__derive::{Deal, DeviceInput, InputAdmission, InputCursor};
        use crate::input::orders::RestorePiece;
        #[cfg(feature = "multiplayer")]
        use crate::input::profile::Piece;
        type Sample = (
            DeviceInput<'static>,
            InputCursor<'static>,
            InputAdmission,
            crate::Device,
            crate::InputContext,
        );
        assert_eq!(
            type_name::<Sample>(),
            "(thrum::frame::input::DeviceInput<'_>, thrum::input::frame::Cursor<'_>, thrum::input::frame::Admission, thrum::frame::pad::Device, thrum::frame::input::InputContext)"
        );
        assert_eq!(
            type_name::<(Deal, RestorePiece)>(),
            "(thrum::input::offer::Deal, thrum::game::save::Piece)"
        );
        #[cfg(feature = "multiplayer")]
        assert_eq!(
            type_name::<(Deal, RestorePiece, Piece)>(),
            "(thrum::input::offer::Deal, thrum::game::save::Piece, thrum::game::save::profile::Piece)"
        );
    }

    #[cfg(feature = "multiplayer")]
    #[test]
    fn the_lobby_builder_and_callbacks_keep_their_declared_names() {
        assert_eq!(
            type_name::<crate::Lobby>(),
            "thrum::game::multiplayer::lobby::Lobby"
        );
        assert_eq!(
            type_name::<crate::StandardLobby>(),
            "thrum::game::multiplayer::lobby::StandardLobby"
        );
        assert_eq!(
            type_name::<dyn crate::HostPanel<(), ()>>(),
            "dyn thrum::game::multiplayer::lobby::setup::HostPanel<(), ()>"
        );
    }

    #[test]
    fn scenes_rules_and_nested_query_arguments_keep_their_declared_names() {
        type Builder = (crate::SceneCamera, crate::Tileset, crate::ConfiguredRules);
        type Roster = (crate::Scene, crate::PlayerLine<'static>);
        type Parameter = crate::Query<'static, Entity, crate::Disabled>;
        type Draw = (
            crate::__derive::Invocation<()>,
            crate::Random,
            crate::__derive::Duration,
        );
        assert_eq!(
            type_name::<Builder>(),
            "(thrum::scene::SceneCamera, thrum::level::tiles::Tileset, thrum::rule::ConfiguredRules)"
        );
        assert_eq!(
            type_name::<Roster>(),
            "(thrum::scene::Scene, thrum::scene::players::PlayerLine<'_>)"
        );
        assert_eq!(
            type_name::<Parameter>(),
            "thrum::rule::query::Query<'_, thrum::entity::Entity, thrum::rule::query::Disabled>"
        );
        assert_eq!(
            type_name::<Draw>(),
            "(thrum::rule::Invocation<()>, thrum::rule::params::Random, thrum::scene::Duration)"
        );
        #[cfg(not(thrum_flat))]
        assert_eq!(
            type_name::<crate::Noises3d>(),
            "thrum::walkers3d::senses::Noises3d"
        );
    }

    #[test]
    fn each_move_points_directly_to_its_original_name() {
        let mut paths = std::collections::BTreeSet::new();
        for &(current, original) in super::MOVED {
            assert!(current.starts_with(super::REACHED) && original.starts_with(super::REACHED));
            assert!(paths.insert(current), "more than one origin for {current}");
            assert_eq!(presented(current), original);
            assert_eq!(presented(original), original);
            let name = current.replacen(super::REACHED, super::OWN, 1);
            let nested = format!("local::{current}, (<{name}>, {current}::new, {current}Ref)");
            assert_eq!(
                presented(&nested),
                format!("local::{current}, (<{original}>, {original}::new, {current}Ref)")
            );
        }
    }

    #[test]
    fn original_paths_apply_to_whole_names_including_nested_arguments() {
        let path = "thrum::ids::entity::Entity";
        let old = "thrum::entity::Entity";
        let nested = format!("fn(&::{path}, [Option<{path}>; 8]) -> <{path} as Thing>::Value");
        let expected = format!("fn(&::{old}, [Option<{old}>; 8]) -> <{old} as Thing>::Value");
        assert_eq!(presented(&nested), expected);
        assert_eq!(as_reached(nested), expected);
        assert_eq!(
            presented("thrum_game::ids::entity::Entity::read"),
            "thrum::entity::Entity::read"
        );
        let other = format!("({path}Ref, {path}_x, {path}2, my{path}, local::{path})");
        assert!(matches!(presented(&other), std::borrow::Cow::Borrowed(text) if text == other));
    }

    #[cfg(not(thrum_flat))]
    #[test]
    fn recorded_level_assets_keep_their_qualified_spelling_inside_aggregates() {
        type Village = (Option<crate::LevelAsset>, [crate::LevelAsset; 2]);
        assert_eq!(
            type_name::<Village>(),
            "(core::option::Option<thrum::level3d::file::LevelAsset>, [thrum::level3d::file::LevelAsset; 2])"
        );
    }
}
