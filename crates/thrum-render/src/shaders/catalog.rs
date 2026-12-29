//! Each 3D family declares its own typed fixed and parameterized programs.
//! The fixed groups also expose their declaration order to the reflection audit.

macro_rules! shader_catalog {
    (
        $($group:ident { $($name:ident => $source:expr;)+ })+
        @variants { $($variant:ident ($($argument:ident : $kind:ty),+) => $body:expr;)+ }
    ) => {
        #[derive(Clone, Copy)]
        pub(crate) enum Shader {
            $($($name,)+)+
            $($variant($($kind),+),)+
        }

        impl Shader {
            pub(crate) fn source(self) -> std::borrow::Cow<'static, str> {
                match self {
                    $($(Self::$name => {
                        if cfg!(thrum_flat) { $crate::shaders::left_out() } else { ($source).into() }
                    })+)+
                    #[cfg(thrum_flat)]
                    _ => $crate::shaders::left_out(),
                    $(
                        #[cfg(not(thrum_flat))]
                        Self::$variant($($argument),+) => ($body).into(),
                    )+
                }
            }

            pub(crate) fn compile(
                self,
                device: &impl $crate::shaders::ShaderDevice,
                label: &str,
            ) -> $crate::device::PipelineInput<wgpu::ShaderModule> {
                $crate::shaders::compile(device, label, self.source())
            }
        }

        $(
            pub(crate) fn $group() -> impl Iterator<Item = (&'static str, Shader)> {
                [$(stringify!($name),)+].into_iter().zip([$(Shader::$name,)+])
            }
        )+
    };
}
pub(crate) use shader_catalog;
