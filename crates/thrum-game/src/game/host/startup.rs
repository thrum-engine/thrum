//! Register declarations in the program that expands these macros. A game can name
//! the public expansion support in `__derive` even though engine storage stays private.

/// Run a function before `main` of the program or library that holds this code.
///
/// ```standalone_crate
/// extern "C" fn early() {}
/// thrum::__at_startup!(early);
/// ```
#[doc(hidden)]
#[macro_export]
macro_rules! __at_startup {
    ($register:ident) => {
        // Each section contains C-ABI startup functions with static storage.
        #[used]
        #[cfg_attr(
            target_vendor = "apple",
            unsafe(link_section = "__DATA,__mod_init_func,mod_init_funcs")
        )]
        #[cfg_attr(
            any(target_os = "linux", target_os = "android", target_family = "wasm"),
            unsafe(link_section = ".init_array")
        )]
        #[cfg_attr(windows, unsafe(link_section = ".CRT$XCU"))]
        static REGISTER: extern "C" fn() = $register;
    };
}

/// Declare typed record names that startup checks even in untaken rule branches.
///
/// ```standalone_crate
/// use thrum::prelude::*;
/// #[derive(Content)] struct Enemy;
/// ids! { const BAT: Id<Enemy> = "bat"; }
/// assert_eq!(BAT, test_id::<Enemy>("bat"));
/// fn later(tick: Tick, enemies: Content<'_, Enemy>) {
///     if tick.seconds() > seconds(100) {
///         let _ = enemies.get(BAT);
///     }
/// }
/// let error = Game::new("Untaken ID")
///     .scene(|scene: &mut Scene| scene.rules(later))
///     .test()
///     .err()
///     .expect("the linked ID must resolve before the first tick");
/// assert_eq!(error.code(), "T0602");
/// assert!(error.to_string().contains("BAT"));
/// ```
#[macro_export]
macro_rules! ids {
    ($( $(#[$attribute:meta])* $visibility:vis const $constant:ident: $ty:ty = $name:literal;)+) => {$(
        $(#[$attribute])*
        $visibility const $constant: $ty = {
            static DECLARATION: $crate::__derive::IdDeclaration = <$ty>::__declare(
                $name, concat!(module_path!(), " at ", file!(), ":", line!()), stringify!($constant),
            );
            extern "C" fn register() { DECLARATION.register(); }

            $crate::__at_startup!(register);
            <$ty>::__declared(&DECLARATION)
        };
    )+};
}

/// Declare the typed names a game defines before play.
///
/// ```standalone_crate
/// use thrum::prelude::*;
/// prefabs! { const BIRD: Prefab = "bird"; }
/// let mut game = Game::new("Birds").prefab(BIRD, ()).scene(|_: &mut Scene| {}).test().unwrap();
/// let bird = game.spawn(BIRD.at(2, 3)).unwrap();
/// assert!(game.alive(bird));
/// ```
#[macro_export]
macro_rules! prefabs {
    ($($visibility:vis const $constant:ident: $ty:ty = $name:literal;)+) => {$(
        $visibility const $constant: $ty = {
            static DECLARATION: $crate::__derive::Declaration = $crate::__derive::Declaration::new(
                $name,
                concat!(module_path!(), " at ", file!(), ":", line!()),
                stringify!($constant),
                <$ty>::__requirement(),
            )
            .with_requirement_name(<$ty>::__requirement_name());
            extern "C" fn register() {
                DECLARATION.__register();
            }

            // SAFETY: Each section expects a pointer to a C-ABI startup
            // function. The pointer and declaration both have static storage.
            #[used]
            #[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__mod_init_func,mod_init_funcs"))]
            #[cfg_attr(any(target_os = "linux", target_os = "android", target_family = "wasm"), unsafe(link_section = ".init_array"))]
            #[cfg_attr(windows, unsafe(link_section = ".CRT$XCU"))]
            static REGISTER: extern "C" fn() = register;
            <$ty>::__declared(&DECLARATION)
        };
    )+};
}

/// Carry the bytes of `src/art.world` in the program. The generated asset catalog says this.
///
/// ```standalone_crate
/// thrum::__scenery!(&thrum::__derive::NO_SCENERY);
/// ```
#[doc(hidden)]
#[macro_export]
macro_rules! __scenery {
    ($bytes:expr) => {
        static __THRUM_SCENERY: $crate::__derive::ScenerySource =
            $crate::__derive::ScenerySource::new(|| {
                let bytes: &'static [u8] = $bytes;
                bytes.into()
            });
        const _: () = {
            #[cfg_attr(
                                target_family = "wasm",
                                unsafe(export_name = concat!("thrum scenery of ", module_path!()))
                            )]
            extern "C" fn register() {
                $crate::__derive::carry_scenery(&__THRUM_SCENERY);
            }
            $crate::__at_startup!(register);
        };
    };
}
