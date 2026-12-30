use std::{
    any::{Any, TypeId},
    borrow::Cow,
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex},
};

use crate::{Error, Result, Seconds, names::type_name};

pub(crate) mod access;
mod deals;
pub(crate) mod input;
mod levels;
pub(crate) mod params;
mod players;
pub(crate) mod query;
mod spatial;
#[cfg(not(thrum_flat))]
pub(crate) mod workers;

use access::{Loans, Signature};
use params::{Context, Param, ParameterList, ReadContext, ReadOnly};

type Invoke<O> = dyn Fn(&mut Context<'_, '_>, &ReadContextParts<'_>) -> Result<O> + Send + Sync;

/// A compiled callback prepared from a Rust rule.
/// ```
/// use thrum::__derive::{Invocation, RuleFunction};
/// let _: Invocation<u32> = (|| 7_u32).compile();
/// ```
#[doc(hidden)]
pub struct Invocation<O> {
    pub(crate) name: &'static str,
    pub(crate) signature: Signature,
    pub(crate) stream: u64,
    pub(crate) identity: RuleIdentity,
    pub(crate) invoke: Box<Invoke<O>>,
}

#[derive(Clone, Copy)]
pub(crate) struct RuleIdentity(Option<TypeId>);

impl<O> Invocation<O> {
    /// Name a rule that the SDK makes for a scene, which `T` stands for.
    pub(crate) fn is_own<T: 'static>(&mut self, name: &'static str) {
        self.name = name;
        self.stream = self
            .signature
            .random_parameter()
            .map_or(0, |_| stream(name));
        self.identity = RuleIdentity(Some(TypeId::of::<T>()));
    }
}

impl RuleIdentity {
    pub(crate) fn id(self) -> Option<TypeId> {
        self.0
    }
    pub(crate) fn of<F: 'static>() -> Self {
        // A named function item has its own zero-sized type. Closures and
        // function pointers cannot supply a distinct, portable name.
        let named =
            size_of::<F>() == 0 && !crate::names::registered::<F>().ends_with("::{{closure}}");
        Self(named.then(TypeId::of::<F>))
    }
}

#[derive(Clone, Copy)]
pub(crate) enum RuleOrigin {
    Scene(&'static str, u32),
    Manual,
}

impl std::fmt::Display for RuleOrigin {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Scene(scene, slot) => write!(out, "scene {scene}, callback {slot}"),
            Self::Manual => out.write_str("game.run"),
        }
    }
}

struct RegisteredRule {
    identity: TypeId,
    origin: RuleOrigin,
    key: &'static str,
}

#[derive(Default)]
pub(crate) struct RuleNames(BTreeMap<Cow<'static, str>, RegisteredRule>);

impl RuleNames {
    pub(crate) fn check(&self, name: &str, identity: TypeId, origin: RuleOrigin) -> Result {
        if let Some(known) = self.0.get(crate::names::presented(name).as_ref())
            && known.identity != identity
        {
            let first = known.origin;
            return Err(Error::refused(
                "T0206",
                name,
                format!("two functions taking Random share this name at {first} and {origin}"),
                "Give one of the two functions another name.",
            ));
        }
        Ok(())
    }

    pub(crate) fn remember(&mut self, name: &'static str, identity: TypeId, origin: RuleOrigin) {
        self.0
            .entry(crate::names::presented(name))
            .or_insert(RegisteredRule {
                identity,
                origin,
                key: name,
            });
    }

    pub(crate) fn register<O>(&mut self, invocation: &Invocation<O>, origin: RuleOrigin) -> Result {
        if let Some(identity) = invocation.random_identity()? {
            self.check(invocation.name, identity, origin)?;
            self.remember(invocation.name, identity, origin);
        }
        Ok(())
    }

    pub(crate) fn run_counters(&self) -> Vec<(&'static str, u64)> {
        // The serialized counter order is by the name the game sees.
        self.0.values().map(|rule| (rule.key, 0)).collect()
    }
}

pub(crate) struct ReadContextParts<'a> {
    pub(crate) entities: &'a crate::runtime::LiveDirectory,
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
    pub(crate) fn check_module(&self, module: crate::RulesModule, route: &str) -> Result {
        module.check(self.name, self.identity.0.is_some(), route)
    }

    pub(crate) fn random_identity(&self) -> Result<Option<TypeId>> {
        let Some(parameter) = self.signature.random_parameter() else {
            return Ok(None);
        };
        self.identity.0.map(Some).ok_or_else(|| {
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
    ) -> Result<O> {
        (self.invoke)(context, parts)
    }
}

/// A prepared named function from a scene's deals line.
///
/// ```
/// fn hold(_: thrum::__derive::Deal) {}
/// ```
#[doc(hidden)]
pub struct Deal(pub(crate) Invocation<Vec<crate::data::value::ValueRef>>);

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

/// Marker used to infer rule parameter types.
/// ```
/// use thrum::{Rules, Tick, __derive::Function};
/// fn require_rule(_: impl Rules<Function<((Tick,), ())>>) {}
/// require_rule(|_: Tick| {});
/// ```
#[doc(hidden)]
pub struct Function<M>(std::marker::PhantomData<M>);

/// Marker used to infer a tuple of rules.
/// ```
/// use thrum::{Rules, __derive::{Function, Group}};
/// type NoArgs = Function<((), ())>;
/// fn require_pair(_: impl Rules<Group<(NoArgs, NoArgs)>>) {}
/// require_pair((|| {}, || {}));
/// ```
#[doc(hidden)]
pub struct Group<M>(std::marker::PhantomData<M>);

/// The parameter types a function is written with, whether or not a rule can take them.
///
/// Asked first, so that the compiler knows each type and names the one that is wrong.
/// ```
/// use thrum::{Tick, __derive::RuleShape};
/// fn shaped<M>(_: impl RuleShape<M, ()>) {}
/// shaped(|_: Tick| {});
/// ```
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "this is not one plain function",
    note = "Give one function, not a tuple. It takes up to eight parameters of `thrum docs rules`. One can be a `#[derive(Params)]` struct that holds more."
)]
pub trait RuleShape<M, O> {}

impl<F: FnMut() -> O, O> RuleShape<(), O> for F {}

/// Parameter and return-type information inferred from a plain Rust function.
/// ```
/// use thrum::{Tick, __derive::RuleFunction};
/// fn require_tick(_: impl RuleFunction<(Tick,), ()>) {}
/// require_tick(|_: Tick| {});
/// ```
#[doc(hidden)]
pub trait RuleFunction<M, O>: RuleShape<M, O> {
    /// Compile the function's parameter adapters.
    /// ```
    /// use thrum::{Tick, __derive::RuleFunction};
    /// fn tick_number(tick: Tick) -> thrum::TickNumber { tick.number() }
    /// let _compiled = tick_number.compile();
    /// ```
    fn compile(self) -> Invocation<O>;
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
    fn compile(self) -> Invocation<O> {
        let function = Mutex::new(self);
        Invocation {
            name: crate::names::registered::<F>(),
            identity: RuleIdentity::of::<F>(),
            stream: 0,
            signature: Signature::default(),
            invoke: Box::new(move |_, _| {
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
            invoke: Box::new(move |_, _| crate::fault::caught(&self)),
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
            invoke: Box::new(move |context, parts| {
                let mut arguments = std::mem::take(&mut context.candidate.execution.arguments);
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
                context.candidate.execution.arguments = arguments;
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
            fn compile(self) -> Invocation<O> {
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

/// An ordinary rule returns nothing or a Thrum result.
/// ```
/// use thrum::__derive::RuleOutput;
/// fn require_output(_: impl RuleOutput) {}
/// require_output(());
/// require_output(thrum::Result::Ok(()));
/// ```
#[doc(hidden)]
pub trait RuleOutput: 'static {
    /// Resolve the outcome of the rule.
    /// ```
    /// use thrum::__derive::RuleOutput;
    /// assert!(().result().is_ok());
    /// let refused: thrum::Result = Err(thrum::Error::invalid("score", "overflow"));
    /// assert_eq!(refused.result().unwrap_err().code(), "T0401");
    /// ```
    /// # Errors
    /// A rule can refuse a tick.
    fn result(self) -> Result;
}

impl RuleOutput for () {
    fn result(self) -> Result {
        Ok(())
    }
}

impl RuleOutput for Result {
    fn result(self) -> Result {
        self
    }
}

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

/// This belongs to one world and never follows a history entry or a page.
#[derive(Default)]
pub(crate) struct ExecutionScratch {
    #[cfg(feature = "dev")]
    diagnostics: Option<crate::fault::Diagnostics>,
    arguments: Arguments,
    pub(crate) changes: Option<Box<crate::run::edits::Changes>>,
    conditions: HashMap<usize, (bool, bool)>,
}

#[derive(Default)]
struct Arguments(HashMap<TypeId, (Loans, Box<dyn Any + Send>)>);

impl Arguments {
    fn get<F: 'static, S: Send + Default + 'static>(
        &mut self,
        family: bool,
    ) -> (&mut Loans, &mut S) {
        let (loans, state) = self
            .0
            .entry(TypeId::of::<F>())
            .or_insert_with(|| (Loans::new(family), Box::new(S::default())));
        (
            loans,
            state
                .downcast_mut()
                .expect("one parameter layout per rule type"),
        )
    }
}

impl ExecutionScratch {
    #[cfg(feature = "dev")]
    pub(crate) fn observe(&mut self, diagnostics: crate::fault::Diagnostics) {
        self.diagnostics = Some(diagnostics);
    }

    #[cfg(feature = "dev")]
    pub(crate) fn diagnostics(&self) -> crate::fault::Diagnostics {
        self.diagnostics
            .clone()
            .unwrap_or_else(crate::fault::Diagnostics::here)
    }

    pub(crate) fn begin(&mut self) {
        self.conditions.clear();
    }

    pub(crate) fn saved(&self, condition: &Condition) -> Option<(bool, bool)> {
        self.conditions
            .get(&std::ptr::from_ref(condition).addr())
            .copied()
    }

    pub(crate) fn remember(&mut self, condition: &Condition, decision: (bool, bool)) {
        // Conditions shared by a group are immutable and live for the entire
        // schedule. Their addresses are only lookup keys for this attempt.
        self.conditions
            .insert(std::ptr::from_ref(condition).addr(), decision);
    }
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
        module: Option<crate::RulesModule>,
    ) -> Result {
        self.signature.validate_route(self.name, "condition")?;
        if let Some(module) = module {
            self.invocation.check_module(module, "condition")?;
        }
        names.register(&self.invocation, origin)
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
                invoke: Box::new(move |ctx, parts| invoke(ctx, parts)?.result()),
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

#[doc(hidden)]
///
/// ```
/// use thrum::prelude::*;
/// #[derive(Phase)] enum Stage { Play }
/// fn needs_phases(_: impl thrum::__derive::PhaseSelection) {}
/// needs_phases(Stage::Play);
/// ```
pub trait PhaseSelection: Send + Sync + 'static {
    ///
    /// ```
    /// use thrum::prelude::*;
    /// use thrum::__derive::PhaseSelection;
    /// #[derive(Phase)] enum Stage { Play, Rest }
    /// assert!(Stage::Play.has(&Stage::Play));
    /// ```
    fn has(&self, phase: &dyn Any) -> bool;

    /// The type and value of the first phase here that is none of the declared ones.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// use thrum::__derive::PhaseSelection;
    /// #[derive(Phase)] enum Stage { Play, Rest }
    /// assert!(Stage::Play.missing(&[&Stage::Play]).is_none());
    /// assert!((Stage::Play, Stage::Rest).missing(&[&Stage::Play]).is_some());
    /// ```
    fn missing(&self, declared: &[&dyn Any]) -> Option<(&'static str, String)>;
}

impl<P: crate::PhaseType> PhaseSelection for P {
    fn has(&self, phase: &dyn Any) -> bool {
        phase.downcast_ref() == Some(self)
    }

    fn missing(&self, declared: &[&dyn Any]) -> Option<(&'static str, String)> {
        let known = declared.iter().any(|phase| self.has(*phase));
        (!known).then(|| (crate::names::registered::<P>(), format!("{self:?}")))
    }
}

macro_rules! phase_selections {
    ($(($($phase:ident $index:tt),+)),+ $(,)?) => {$(
        impl<P: crate::PhaseType> PhaseSelection for ($(phase_selections!(@type P, $phase),)+) {
            fn has(&self, phase: &dyn Any) -> bool {
                let Some(phase) = phase.downcast_ref::<P>() else { return false; };
                $(phase == &self.$index)||+
            }

            fn missing(&self, declared: &[&dyn Any]) -> Option<(&'static str, String)> {
                None$(.or_else(|| self.$index.missing(declared)))+
            }
        }
    )+};
    (@type $ty:ty, $phase:ident) => { $ty };
}
phase_selections!((A 0, B 1), (A 0, B 1, C 2), (A 0, B 1, C 2, D 3));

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
        let mut own = crate::physics::step.compile();
        own.name = "implementation::moved::step";
        own.name_sdk_step();
        assert_eq!(own.name, "thrum::physics::step");
        let mut authored = internal_draw.compile();
        let name = authored.name;
        authored.name_sdk_step();
        assert_eq!(authored.name, name);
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
