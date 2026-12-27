# Other people's crates that Thrum changes

Each folder is a crate as crates.io has it, with Thrum's changes made. `*-patches` holds those changes and nothing else,
to be read or to be made again on the next version. Each crate keeps its own licence, which is in its folder.

| Crate | What Thrum changes in it |
|---|---|
| [wgpu](wgpu-30.0.1) | A page can ask which objects are hidden. The list of ray instances stops at the last slot ever written ([patches](wgpu-patches)) |
| [wgpu-core](wgpu-core-30.0.1) | A Mac keeps compiled pipelines for the next start. Each ray scene tracks a shared mesh once ([patches](wgpu-core-patches)) |
| [wgpu-hal](wgpu-hal-30.0.1) | Metal pipeline archives, pipelines compiled together, the time of each stage and ray instances packed directly into the upload ([patches](wgpu-hal-patches)) |
| [raw-window-metal](raw-window-metal-1.1.0) | Another name for its Objective-C class, so that a game can have the released crate beside it ([patch](raw-window-metal-patches)) |

The changed crates are compiled into the engine and are published nowhere under their makers' names. A fault that you
find in one while you use Thrum is Thrum's to look at first.
