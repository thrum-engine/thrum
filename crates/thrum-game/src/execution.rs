//! Compile and invoke a rule against one caller-supplied attempt. Scheduled
//! closures live in the immutable program. The world supplies their loans and
//! scratch each time they run.
use std::{
    any::{Any, TypeId},
    sync::{Arc, Mutex},
};

use crate::{Error, Result, Seconds, names::type_name};

use crate::rule::{
    Function, Group, PhaseSelection, RuleIdentity, RuleNames, RuleOrigin, RuleOutput, RuleShape,
    access,
};

pub(crate) mod callbacks;
mod content;
mod deals;
pub(crate) mod hit_stop;
pub(crate) mod input;
mod levels;
pub(crate) mod params;
pub(crate) mod phase;
mod players;
pub(crate) mod program;
pub(crate) mod query;
pub(crate) mod scene;
mod spatial;
pub(crate) mod tiles;
#[cfg(not(thrum_flat))]
pub(crate) mod workers;

use access::Signature;
use params::{Context, Param, ParameterList, ReadContext, ReadOnly};

// A manual rule may hold a mutable capture. Include its call mode in the
// function signature itself so it cannot enter a shared schedule, even if a
// caller takes the boxed function apart from its declaration.
type Invoke<O, Mode> =
    dyn Fn(&mut Context<'_, '_>, &ReadContextParts<'_>, Mode) -> Result<O> + Send + Sync;

/// Call-mode marker for immediate, non-scheduled callbacks.
///
/// ```
/// use thrum::prelude::*;
/// let mut game = Game::new("Immediate").scene(|_: &mut Scene| {}).test().unwrap();
/// assert_eq!(game.run(|| 7_u32).unwrap(), 7);
/// ```
#[doc(hidden)]
#[derive(Default)]
pub struct Immediate;

/// A compiled callback prepared from a Rust rule.
/// ```
/// use thrum::__derive::{Invocation, ScheduledFunction};
/// let _: Invocation<u32> = (|| 7_u32).schedule();
/// ```
#[doc(hidden)]
pub struct Invocation<O, Mode = ()> {
    pub(crate) name: &'static str,
    pub(crate) signature: Signature,
    pub(crate) stream: u64,
    pub(crate) identity: RuleIdentity,
    pub(crate) invoke: Box<Invoke<O, Mode>>,
}

impl<O, Mode> Invocation<O, Mode> {
    /// Name a rule that the SDK makes for a scene, which `T` stands for.
    pub(crate) fn is_own<T: 'static>(&mut self, name: &'static str) {
        self.name = name;
        self.stream = self
            .signature
            .random_parameter()
            .map_or(0, |_| stream(name));
        self.identity = RuleIdentity::sdk::<T>();
    }
}

pub(crate) struct ReadContextParts<'a> {
    pub(crate) entities: &'a crate::ids::LiveDirectory,
    pub(crate) executor: thrum_core::sim::Executor,
    pub(crate) tick: crate::Tick,
    pub(crate) seed: u64,
    pub(crate) stream: u64,
    pub(crate) run: u64,
    pub(crate) stage: crate::scene::Landing,
    pub(crate) names: &'a Arc<crate::scene::Names>,
    pub(crate) read_answers: crate::input::offer::ReadAnswers,
    pub(crate) player: Option<(crate::Player, Option<crate::Entity>)>,
}

impl<O> Invocation<O> {
    pub(crate) fn check_module(
        &self,
        module: crate::definition::registration::RuleSource,
        route: &str,
    ) -> Result {
        module.check(self.name, self.identity.id().is_some(), route)
    }

    pub(crate) fn register(&self, names: &mut RuleNames, origin: RuleOrigin) -> Result {
        if let Some(identity) = self.random_identity()? {
            names.check(self.name, identity, origin)?;
            names.remember(self.name, identity, origin);
        }
        Ok(())
    }
}

impl<O, Mode> Invocation<O, Mode> {
    pub(crate) fn random_identity(&self) -> Result<Option<TypeId>> {
        let Some(parameter) = self.signature.random_parameter() else {
            return Ok(None);
        };
        self.identity.id().map(Some).ok_or_else(|| {
            Error::refused(
                "T0204",
                format!("{}, {parameter}", self.name),
                "only a named function has a portable identity for Random",
                "Write a named function and pass it directly.",
            )
        })
    }

    pub(crate) fn call(
        &self,
        context: &mut Context<'_, '_>,
        parts: &ReadContextParts<'_>,
    ) -> Result<O>
    where
        Mode: Default,
    {
        (self.invoke)(context, parts, Mode::default())
    }
}

/// A prepared named function from a scene's deals line.
///
/// ```
/// fn hold(_: thrum::__derive::Deal) {}
/// ```
#[doc(hidden)]
pub struct Deal {
    callback: Invocation<Vec<crate::data::value::ValueRef>>,
    registration: Option<crate::input::offer::RegisteredDeal>,
}

impl Deal {
    pub(crate) fn callback(&self) -> &Invocation<Vec<crate::data::value::ValueRef>> {
        &self.callback
    }

    pub(crate) fn registration(&self) -> Option<crate::input::offer::RegisteredDeal> {
        self.registration
    }
}

/// A function or tuple of functions listed in a scene's deals line.
///
/// ```
/// fn choices() -> [u32; 2] { [1, 2] }
/// thrum::Scene::<()>::default().deals(choices);
/// ```
#[doc(hidden)]
pub trait Deals<M> {
    /// Prepare the functions without calling them.
    ///
    /// ```
    /// use thrum::__derive::Deals;
    /// fn cards() -> [u32; 1] { [2] }
    /// let mut deals = Vec::new();
    /// cards.collect(&mut deals);
    /// assert_eq!(deals.len(), 1);
    /// ```
    fn collect(self, deals: &mut Vec<Deal>);
}

/// Parameter and return-type information inferred from a plain Rust function.
/// ```
/// use thrum::{Tick, __derive::RuleFunction};
/// fn require_tick(_: impl RuleFunction<(Tick,), ()>) {}
/// require_tick(|_: Tick| {});
/// ```
#[doc(hidden)]
pub trait RuleFunction<M, O>: RuleShape<M, O> {
    /// Compile the function for a single call to [`crate::TestGame::run`].
    /// ```
    /// use thrum::{Tick, __derive::RuleFunction};
    /// fn tick_number(tick: Tick) -> thrum::TickNumber { tick.number() }
    /// let _compiled = tick_number.compile();
    /// ```
    fn compile(self) -> Invocation<O, Immediate>;
}

/// A function whose parameters permit reads alone.
/// ```
/// use thrum::{Tick, __derive::ReadFunction};
/// fn require_condition(_: impl ReadFunction<(Tick,), bool>) {}
/// require_condition(|_: Tick| true);
/// ```
#[doc(hidden)]
pub trait ReadFunction<M, O>: ScheduledFunction<M, O> {}

/// A scheduled rule cannot mutate captured state.
/// ```
/// use thrum::{Tick, __derive::ScheduledFunction};
/// fn require_scheduled(_: impl ScheduledFunction<(Tick,), ()>) {}
/// let limit = 5;
/// require_scheduled(move |_: Tick| assert_eq!(limit, 5));
/// ```
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "this is not a rule: one function whose every parameter a rule may take",
    note = "A rule takes up to eight parameters: queries, resources, `Tick`, `Entities`, `Level3d` and the rest of `thrum docs rules`.",
    note = "A `control` function may also take the character's own components, such as `&mut Transform3d`, and its player's actions. Give `control` one function, not a tuple.",
    note = "Take Ui, Outbox or anything of the screen in a frame function registered with Scene::each_frame."
)]
pub trait ScheduledFunction<M, O>: RuleFunction<M, O> + Send + Sync {
    /// Bind an immutable callback to the parameter scratch of its caller.
    /// ```
    /// use thrum::__derive::ScheduledFunction;
    /// let _rule = (|| 7_u32).schedule();
    /// ```
    fn schedule(self) -> Invocation<O>;
}

impl<F, O: 'static> RuleFunction<(), O> for F
where
    F: FnMut() -> O + Send + 'static,
{
    fn compile(self) -> Invocation<O, Immediate> {
        let function = Mutex::new(self);
        Invocation {
            name: crate::names::registered::<F>(),
            identity: RuleIdentity::of::<F>(),
            stream: 0,
            signature: Signature::default(),
            invoke: Box::new(move |_, _, Immediate| {
                crate::fault::caught(&mut *function.lock().expect("immediate callback"))
            }),
        }
    }
}

impl<F: Fn() -> O + Send + Sync + 'static, O: 'static> ScheduledFunction<(), O> for F {
    fn schedule(self) -> Invocation<O> {
        Invocation {
            name: crate::names::registered::<F>(),
            identity: RuleIdentity::of::<F>(),
            stream: 0,
            signature: Signature::default(),
            invoke: Box::new(move |_, _, ()| crate::fault::caught(&self)),
        }
    }
}
impl<F: Fn() -> O + Send + Sync + 'static, O: 'static> ReadFunction<(), O> for F {}

fn stream(name: &str) -> u64 {
    crate::names::presented(name)
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
}

// Only the immediate TestGame::run adapter accepts a mutable capture. Compiled
// schedules store the function itself. Parameters have one scratch per world,
// including parameters with non-Sync state.
macro_rules! callback {
    (immediate, $function:expr) => {
        Mutex::new($function)
    };
    (scheduled, $function:expr) => {
        $function
    };
}

macro_rules! invoke {
    (immediate, $function:ident, $($arg:ident),*) => { ($function.lock().expect("immediate callback"))($($arg),*) };
    (scheduled, $function:ident, $($arg:ident),*) => { $function($($arg),*) };
}

macro_rules! compile_rule {
    ($mode:ident, $f:ident, $function:expr, $($parameter:ident $value:ident $index:tt),*) => {{
        let mut list = ParameterList::default();
        $($parameter::describe(&format!("parameter {} ({})", $index + 1, type_name::<$parameter>()), &mut list);)*
        let name = crate::names::registered::<$f>();
        let stream = list.0.random_parameter().map_or(0, |_| stream(name));
        let loan_types = list.0.loan_types();
        let family = list.0.reads_family();
        let callback = callback!($mode, $function);
        Invocation {
            name,
            identity: RuleIdentity::of::<$f>(),
            stream,
            signature: list.0,
            invoke: Box::new(move |context, parts, _mode| {
                let mut arguments = context.candidate.execution.take_arguments();
                let (loans, state) = arguments.get::<($f, $($parameter,)*), ($($parameter::State,)*)>(family);
                let result = (|| {
                    let read = ReadContext {
                        world: None,
                        loans: None,
                        #[cfg(feature = "multiplayer")]
                        controller: context.controller.as_deref(),
                        #[cfg(feature = "multiplayer")]
                        controller_resources: context.controller_resources,
                        columns: context.columns,
                        bindings: context.bindings,
                        candidate: context.candidate,
                        entities: parts.entities,
                        executor: parts.executor,
                        tick: parts.tick,
                        name,
                        seed: parts.seed,
                        stream: parts.stream,
                        run: parts.run,
                        stage: parts.stage,
                        names: parts.names,
                        player: parts.player,
                        read_answers: parts.read_answers,
                    };
                    {
                        let world = context.world.as_deref().map(thrum_core::sim::WorldTxn::read);
                        let preparing = ReadContext { world: world.as_ref(), ..read };
                        $($parameter::read(&mut state.$index, &preparing)?;)*
                    }
                    if let Some(world) = &mut context.world {
                        context.bindings.prepare_loans(world, &loan_types, loans);
                    }
                    let read = ReadContext { loans: Some(loans), ..read };
                    let output = crate::fault::caught(|| {
                        $(let $value = $parameter::item(&mut state.$index, &read);)*
                        invoke!($mode, callback, $($value),*)
                    });
                    loans.clear();
                    let journal = Ok(());
                    $(let journal = journal.and($parameter::journal(&mut state.$index, context));)*
                    let output = output?;
                    journal?;
                    $($parameter::write(&mut state.$index, context)?;)*
                    Ok(output)
                })();
                context.candidate.execution.return_arguments(arguments);
                result
            }),
        }
    }};
}

macro_rules! functions {
    ($(($($parameter:ident $value:ident $index:tt),*)),+ $(,)?) => {$(
        impl<F: FnMut($($parameter),*) -> O, O, $($parameter,)*> RuleShape<($($parameter,)*), O> for F {}

        impl<F, O: 'static, $($parameter,)*> RuleFunction<($($parameter,)*), O> for F
        where
            F: FnMut($($parameter),*) -> O + for<'t> FnMut($($parameter::Item<'t>),*) -> O + Send + 'static,
            $($parameter: Param + 'static,)*
        {
            fn compile(self) -> Invocation<O, Immediate> {
                compile_rule!(immediate, F, self, $($parameter $value $index),*)
            }
        }

        impl<F, O, $($parameter,)*> ScheduledFunction<($($parameter,)*), O> for F
        where
            F: Fn($($parameter),*) -> O + for<'t> Fn($($parameter::Item<'t>),*) -> O + Send + Sync + 'static,
            O: 'static,
            $($parameter: Param + 'static,)*
        {
            fn schedule(self) -> Invocation<O> {
                compile_rule!(scheduled, F, self, $($parameter $value $index),*)
            }
        }

        impl<F, O, $($parameter,)*> ReadFunction<($($parameter,)*), O> for F
        where
            F: ScheduledFunction<($($parameter,)*), O>,
            $($parameter: ReadOnly,)*
        {}
    )+};
}

functions!(
    (A a 0),
    (A a 0, B b 1),
    (A a 0, B b 1, C c 2),
    (A a 0, B b 1, C c 2, D d 3),
    (A a 0, B b 1, C c 2, D d 3, E e 4),
    (A a 0, B b 1, C c 2, D d 3, E e 4, F0 f 5),
    (A a 0, B b 1, C c 2, D d 3, E e 4, F0 f 5, G g 6),
    (A a 0, B b 1, C c 2, D d 3, E e 4, F0 f 5, G g 6, H h 7),
);

/// One registered rule and its activation condition.
/// ```
/// use thrum::{Rules, __derive::Rule};
/// let mut rules: Vec<Rule> = Vec::new();
/// (|| {}).into_rules(&mut rules);
/// assert_eq!(rules.len(), 1);
/// ```
#[doc(hidden)]
pub struct Rule {
    #[cfg(feature = "dev")]
    pub(crate) written_order: usize,
    pub(crate) invoke: Invocation<()>,
    pub(crate) cadence: Option<Seconds>,
    pub(crate) conditions: Vec<Arc<Condition>>,
    pub(crate) control: bool,
    #[cfg(feature = "multiplayer")]
    pub(crate) unpredicted: bool,
    pub(crate) even_when_paused: bool,
    pub(crate) phases: Vec<Arc<dyn PhaseSelection>>,
}

impl Rule {
    /// Prediction and the authority both consult this decision before invoking conditions.
    pub(crate) fn skipped_for(
        &self,
        phase: Option<&dyn Any>,
        elapsed: u64,
        rate: u32,
    ) -> Option<&'static str> {
        if !self.allows_phase(phase) {
            Some("inactive_phase")
        } else if self.cadence.is_some_and(|interval| {
            elapsed == 0 || !elapsed.is_multiple_of(interval.ticks(rate).max(1))
        }) {
            Some("cadence")
        } else {
            None
        }
    }

    pub(crate) fn allows_phase(&self, phase: Option<&dyn Any>) -> bool {
        self.phases.is_empty()
            || phase.is_some_and(|phase| self.phases.iter().all(|selection| selection.has(phase)))
    }
}

pub(crate) struct Condition {
    pub(crate) name: &'static str,
    pub(crate) signature: Signature,
    pub(crate) invocation: Invocation<bool>,
}

impl Condition {
    pub(crate) fn is_own<T: 'static>(&mut self, name: &'static str) {
        self.name = name;
        self.invocation.is_own::<T>(name);
    }

    fn new(invocation: Invocation<bool>) -> Self {
        Self {
            name: invocation.name,
            signature: invocation.signature.clone(),
            invocation,
        }
    }

    pub(crate) fn register(
        &self,
        names: &mut RuleNames,
        origin: RuleOrigin,
        module: Option<crate::definition::registration::RuleSource>,
    ) -> Result {
        self.signature.validate_route(self.name, "condition")?;
        if let Some(module) = module {
            self.invocation.check_module(module, "condition")?;
        }
        self.invocation.register(names, origin)
    }
}

impl Rule {
    pub(crate) fn new<M, O: RuleOutput>(function: impl ScheduledFunction<M, O>) -> Self {
        let Invocation {
            name,
            signature,
            stream,
            identity,
            invoke,
        } = function.schedule();
        Self {
            invoke: Invocation {
                name,
                signature,
                stream,
                identity,
                invoke: Box::new(move |ctx, parts, mode| invoke(ctx, parts, mode)?.result()),
            },
            #[cfg(feature = "dev")]
            written_order: 0,
            cadence: None,
            conditions: Vec::new(),
            control: false,
            #[cfg(feature = "multiplayer")]
            unpredicted: false,
            even_when_paused: false,
            phases: Vec::new(),
        }
    }
}

/// A plain function, configured rule, or nested tuple of rules.
/// ```
/// use thrum::{Rules, Scene};
/// fn add<M>(scene: &mut Scene, rules: impl Rules<M>) {
///     scene.rules(rules);
/// }
/// add(&mut Scene::default(), (|| {}, || {}));
/// ```
#[diagnostic::on_unimplemented(
    message = "this is not a rule, or a tuple of rules",
    note = "A rule is a plain function that returns nothing or `thrum::Result`, and takes up to eight parameters of `thrum docs rules`. One can be a `#[derive(Params)]` struct that holds more. A tuple holds up to seven rules."
)]
pub trait Rules<M>: Scheduling<M> {
    /// Build the ordered list of registered rules.
    /// ```
    /// use thrum::Rules;
    /// let mut rules = Vec::new();
    /// (|| {}, || {}).into_rules(&mut rules);
    /// assert_eq!(rules.len(), 2);
    /// ```
    #[doc(hidden)]
    fn into_rules(self, out: &mut Vec<Rule>);
}

/// When a rule, or a tuple of rules, runs: how often, in which phases and on what condition.
///
/// ```
/// use thrum::prelude::*;
/// #[derive(Phase)] enum Stage { Play }
/// fn drain() {}
/// let _ = drain.every(seconds(1)).during(Stage::Play);
/// ```
#[diagnostic::on_unimplemented(
    message = "this is not a rule, or a tuple of rules",
    note = "A rule is a plain function that returns nothing or `thrum::Result`, and takes up to eight parameters of `thrum docs rules`. One can be a `#[derive(Params)]` struct that holds more. A tuple holds up to seven rules."
)]
pub trait Scheduling<M>: Sized {
    /// Run this rule or group once at the end of each interval.
    /// ```
    /// use thrum::prelude::*;
    /// fn advance(_: Tick) {}
    /// let _ = advance.every(seconds(2));
    /// ```
    fn every(self, interval: Seconds) -> ConfiguredRules
    where
        Self: Rules<M>,
    {
        let mut rules = Vec::new();
        self.into_rules(&mut rules);
        for rule in &mut rules {
            rule.cadence = Some(interval);
        }
        ConfiguredRules(rules)
    }

    /// Run this rule or group only during the given phase or tuple of phases.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Phase)] enum Stage { Play, Overtime }
    /// let _ = (|| {}, || {}).during((Stage::Play, Stage::Overtime));
    /// ```
    fn during(self, phases: impl PhaseSelection) -> ConfiguredRules
    where
        Self: Rules<M>,
    {
        let mut rules = Vec::new();
        self.into_rules(&mut rules);
        let phases: Arc<dyn PhaseSelection> = Arc::new(phases);
        for rule in &mut rules {
            rule.phases.push(Arc::clone(&phases));
        }
        ConfiguredRules(rules)
    }

    /// Run this rule or group in ticks where a read-only condition holds.
    /// ```
    /// use thrum::prelude::*;
    /// fn advance(_: Tick) {}
    /// fn active(_: Tick) -> bool { true }
    /// let _ = (advance, advance).when(active);
    /// ```
    fn when<C, CM>(self, condition: C) -> ConfiguredRules
    where
        Self: Rules<M>,
        C: RuleShape<CM, bool> + ReadFunction<CM, bool>,
    {
        let mut rules = Vec::new();
        self.into_rules(&mut rules);
        let condition = Arc::new(Condition::new(condition.schedule()));
        for rule in &mut rules {
            rule.conditions.push(Arc::clone(&condition));
        }
        ConfiguredRules(rules)
    }

    /// Run these rules when a paused tick admits input.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn accept_join() {}
    /// let _game = Game::new("Room").scene(|scene: &mut Scene| {
    ///     scene.rules(accept_join.even_when_paused());
    /// });
    /// ```
    fn even_when_paused(self) -> ConfiguredRules
    where
        Self: Rules<M>,
    {
        let mut rules = Vec::new();
        self.into_rules(&mut rules);
        for rule in &mut rules {
            rule.even_when_paused = true;
        }
        ConfiguredRules(rules)
    }
}

/// An ordered rule or group with a cadence or condition.
/// ```
/// use thrum::{ConfiguredRules, prelude::*};
/// let updates: ConfiguredRules = (|| {}).every(seconds(2)).when(|| true);
/// Scene::<()>::default().rules(updates);
/// ```
pub struct ConfiguredRules(Vec<Rule>);

impl Scheduling<()> for ConfiguredRules {}
impl Rules<()> for ConfiguredRules {
    fn into_rules(self, out: &mut Vec<Rule>) {
        out.extend(self.0);
    }
}

impl<F: RuleShape<M, O>, M, O> Scheduling<Function<(M, O)>> for F {}

impl<F, M, O> Rules<Function<(M, O)>> for F
where
    F: ScheduledFunction<M, O>,
    O: RuleOutput,
{
    fn into_rules(self, out: &mut Vec<Rule>) {
        out.push(Rule::new(self));
    }
}

macro_rules! rule_tuples {
    ($(($($ty:ident $marker:ident $binding:ident),+)),+ $(,)?) => {$(
        impl<$($ty: Scheduling<$marker>, $marker,)+> Scheduling<Group<($($marker,)+)>> for ($($ty,)+) {}

        impl<$($ty: Rules<$marker>, $marker,)+> Rules<Group<($($marker,)+)>> for ($($ty,)+) {
            fn into_rules(self, out: &mut Vec<Rule>) {
                let ($($binding,)+) = self;
                $($binding.into_rules(out);)+
            }
        }
    )+};
}

rule_tuples!((A MA a), (A MA a, B MB b), (A MA a, B MB b, C MC c), (A MA a, B MB b, C MC c, D MD d), (A MA a, B MB b, C MC c, D MD d, E ME e), (A MA a, B MB b, C MC c, D MD d, E ME e, F MF f), (A MA a, B MB b, C MC c, D MD d, E ME e, F MF f, G MG g));

#[cfg(test)]
mod sdk_names {
    use super::{RuleFunction, RuleNames, RuleOrigin, stream};
    use crate::Random;
    use std::any::TypeId;

    fn internal_draw(_: Random) {}

    #[test]
    fn only_a_builtin_receives_the_stable_step_name() {
        let builtins = [
            (crate::physics::step.compile(), "thrum::physics::step"),
            #[cfg(not(thrum_flat))]
            (crate::physics3d::step.compile(), "thrum::physics3d::step"),
            #[cfg(not(thrum_flat))]
            (crate::walkers3d::step.compile(), "thrum::walkers3d::step"),
            #[cfg(not(thrum_flat))]
            (crate::doors3d::step.compile(), "thrum::doors3d::step"),
        ];
        for (mut own, name) in builtins {
            let item = own.identity.id();
            own.name = "implementation::moved::step";
            crate::simulation::steps::name(&mut own);
            assert_eq!(own.name, name);
            assert_eq!(own.identity.id(), item);
        }
        let mut authored = internal_draw.compile();
        let expected = (authored.name, authored.stream, authored.identity.id());
        crate::simulation::steps::name(&mut authored);
        assert_eq!(
            (authored.name, authored.stream, authored.identity.id()),
            expected
        );
    }

    #[test]
    fn assigning_an_engine_name_also_changes_the_random_stream() {
        let mut call = internal_draw.compile();
        let original = call.stream;
        call.is_own::<()>("thrum::sample");
        assert_ne!(original, call.stream);
        assert_eq!(call.stream, stream("thrum::sample"));
    }

    #[test]
    fn moved_rules_keep_their_random_stream_and_their_slot_in_a_recording() {
        let current = "thrum_game::ids::entity::Entity::draw";
        let original = "thrum::entity::Entity::draw";
        let other = "thrum_actor::draw";
        assert_eq!(stream(current), stream(original));
        let mut names = RuleNames::default();
        names.remember(other, TypeId::of::<u16>(), RuleOrigin::Manual);
        names.remember(current, TypeId::of::<u32>(), RuleOrigin::Manual);
        assert_eq!(names.run_counters(), [(current, 0), (other, 0)]);
        let duplicate = names
            .check(original, TypeId::of::<u8>(), RuleOrigin::Manual)
            .expect_err("one function per stream");
        assert!(duplicate.to_string().contains("T0206"));
    }
}
