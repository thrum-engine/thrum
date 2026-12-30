use std::any::TypeId;

use crate::{
    Angle, Cooldown, Layer, Mark, Num, Part, PhaseClock, Result, Rot3, Seconds, Side, Text,
    TickNumber, Tilemap, Timer, Vec2, Vec3, num, seconds, vec2, vec3,
};

use super::{ContentField, ContentInput, ContentShape, ContentType, FieldCheck, Id};

macro_rules! serde_fields {
    ($sample:literal: $($ty:ty),+) => {$(
        impl ContentField for $ty {
            fn decode(input: ContentInput<'_>) -> Result<Self> {
                input.parse()
            }
            fn sample() -> Option<String> {
                Some($sample.into())
            }
        }
    )+};
}

serde_fields!("()": ());
serde_fields!("true": bool);
serde_fields!("'a'": char);
serde_fields!("\"name\"": String);
serde_fields!("3": u8, u16, u32, u64, u128, i8, i16, i32, i64, i128);

impl ContentField for Num {
    fn sample() -> Option<String> {
        Some("1.5".into())
    }
    fn decode(input: ContentInput<'_>) -> Result<Self> {
        let value: f32 = input.parse()?;
        if value.is_finite() {
            Ok(num(value))
        } else {
            Err(input.error("T0601", "expected a finite decimal"))
        }
    }
}

impl ContentField for Seconds {
    fn sample() -> Option<String> {
        Some("2.5".into())
    }
    fn decode(input: ContentInput<'_>) -> Result<Self> {
        let value: f64 = input.parse()?;
        if value.is_finite() && value >= 0.0 {
            Ok(seconds(value))
        } else {
            Err(input.error("T0601", "expected a finite, nonnegative duration"))
        }
    }
}

impl ContentField for Vec2 {
    fn sample() -> Option<String> {
        Some("(1.5, 2.0)".into())
    }
    fn decode(input: ContentInput<'_>) -> Result<Self> {
        let shape = ContentShape::Tuple(2);
        let fields = input.fields("", shape)?;
        fields.check(shape)?;
        Ok(vec2(fields.indexed::<Num>(0)?, fields.indexed::<Num>(1)?))
    }
}

impl ContentField for Vec3 {
    fn sample() -> Option<String> {
        Some("(1.5, 2.0, 3.0)".into())
    }
    fn decode(input: ContentInput<'_>) -> Result<Self> {
        let shape = ContentShape::Tuple(3);
        let fields = input.fields("", shape)?;
        fields.check(shape)?;
        Ok(vec3(
            fields.indexed::<Num>(0)?,
            fields.indexed::<Num>(1)?,
            fields.indexed::<Num>(2)?,
        ))
    }
}

impl ContentField for Angle {
    fn sample() -> Option<String> {
        Some("Degrees(90.0)".into())
    }
    fn decode(input: ContentInput<'_>) -> Result<Self> {
        let (kind, fields) = input.variant(
            "Angle",
            &[
                ("Degrees", ContentShape::Tuple(1)),
                ("Turns", ContentShape::Tuple(1)),
            ],
        )?;
        let number = fields.indexed::<Num>(0)?;
        Ok(if kind == 0 {
            Self::degrees(number)
        } else {
            Self::turns(number)
        })
    }
}

impl ContentField for Rot3 {
    fn sample() -> Option<String> {
        Angle::sample()
    }
    fn decode(input: ContentInput<'_>) -> Result<Self> {
        Angle::decode(input).map(Self::about_y)
    }
}

impl ContentField for TickNumber {
    fn sample() -> Option<String> {
        u64::sample()
    }
    fn decode(input: ContentInput<'_>) -> Result<Self> {
        input.parse().map(Self)
    }
}

impl ContentField for PhaseClock {
    fn sample() -> Option<String> {
        Some("(elapsed: 2.5, remaining: None)".into())
    }
    fn decode(input: ContentInput<'_>) -> Result<Self> {
        let shape = ContentShape::Named(&["elapsed", "remaining"]);
        let fields = input.fields("PhaseClock", shape)?;
        fields.check(shape)?;
        let clock = Self::at(fields.named::<Seconds>("elapsed")?);
        Ok(match fields.named::<Option<Seconds>>("remaining")? {
            Some(left) => clock.ending_in(left),
            None => clock,
        })
    }
}

impl ContentField for Timer {
    fn sample() -> Option<String> {
        Some("Idle".into())
    }
    fn decode(input: ContentInput<'_>) -> Result<Self> {
        input.variant("Timer", &[("Idle", ContentShape::Unit)])?;
        Ok(Self::IDLE)
    }
}

impl ContentField for Cooldown {
    fn sample() -> Option<String> {
        Some("Ready".into())
    }
    fn decode(input: ContentInput<'_>) -> Result<Self> {
        input.variant("Cooldown", &[("Ready", ContentShape::Unit)])?;
        Ok(Self::READY)
    }
}

impl ContentField for Side {
    fn sample() -> Option<String> {
        Some("Left".into())
    }
    fn decode(input: ContentInput<'_>) -> Result<Self> {
        let (variant, _) = input.variant(
            "Side",
            &[("Left", ContentShape::Unit), ("Right", ContentShape::Unit)],
        )?;
        Ok(if variant == 0 {
            Self::Left
        } else {
            Self::Right
        })
    }
}

impl ContentField for Layer {
    fn sample() -> Option<String> {
        String::sample()
    }
    fn decode(input: ContentInput<'_>) -> Result<Self> {
        let name: String = input.parse()?;
        #[cfg(feature = "dev")]
        if let Some(lookup) = input.lookup {
            lookup.layers.borrow_mut().keep(&name);
        }
        Ok(Self::new(&name))
    }
}

impl ContentField for Mark {
    fn sample() -> Option<String> {
        String::sample()
    }
    fn decode(input: ContentInput<'_>) -> Result<Self> {
        let name: String = input.parse()?;
        Ok(Self::from_name(&name))
    }
}

impl ContentField for Part {
    fn sample() -> Option<String> {
        String::sample()
    }
    fn decode(input: ContentInput<'_>) -> Result<Self> {
        let name: String = input.parse()?;
        Ok(Self::from_name(&name))
    }
}

impl<const N: usize> ContentField for Text<N> {
    fn sample() -> Option<String> {
        Some(if N < 4 { "\"\"" } else { "\"name\"" }.into())
    }
    fn decode(input: ContentInput<'_>) -> Result<Self> {
        let value: String = input.parse()?;
        Ok(Self::from(value.as_str()))
    }
}

impl<T: ContentField> ContentField for Option<T> {
    fn declares_water(path: &mut Vec<TypeId>) -> bool {
        T::declares_water(path)
    }

    fn declares_spatial(path: &mut Vec<TypeId>) -> bool {
        T::declares_spatial(path)
    }

    fn sample() -> Option<String> {
        Some(T::sample().map_or("None".into(), |some| format!("Some({some})")))
    }
    fn decode(input: ContentInput<'_>) -> Result<Self> {
        input.option()
    }
    fn check(&mut self, check: &mut FieldCheck<'_>) -> Result {
        self.as_mut().map_or(Ok(()), |value| value.check(check))
    }
    fn references(&self, check: &mut FieldCheck<'_>) -> Result {
        self.as_ref()
            .map_or(Ok(()), |value| value.references(check))
    }
}

impl<T: ContentField> ContentField for Vec<T> {
    fn declares_water(path: &mut Vec<TypeId>) -> bool {
        T::declares_water(path)
    }

    fn declares_spatial(path: &mut Vec<TypeId>) -> bool {
        T::declares_spatial(path)
    }

    fn sample() -> Option<String> {
        Some(format!("[{}]", T::sample().unwrap_or_default()))
    }
    fn decode(input: ContentInput<'_>) -> Result<Self> {
        input.sequence()
    }
    fn check(&mut self, check: &mut FieldCheck<'_>) -> Result {
        self.iter_mut()
            .enumerate()
            .try_for_each(|(index, value)| check.index(index, |check| value.check(check)))
    }
    fn references(&self, check: &mut FieldCheck<'_>) -> Result {
        self.iter()
            .enumerate()
            .try_for_each(|(index, value)| check.index(index, |check| value.references(check)))
    }
}

impl<T: ContentField, const N: usize> ContentField for [T; N] {
    fn declares_water(path: &mut Vec<TypeId>) -> bool {
        T::declares_water(path)
    }

    fn declares_spatial(path: &mut Vec<TypeId>) -> bool {
        T::declares_spatial(path)
    }

    fn sample() -> Option<String> {
        Some(format!("[{}]", vec![T::sample()?; N].join(", ")))
    }
    fn decode(input: ContentInput<'_>) -> Result<Self> {
        input.array()
    }
    fn check(&mut self, check: &mut FieldCheck<'_>) -> Result {
        self.iter_mut()
            .enumerate()
            .try_for_each(|(index, value)| check.index(index, |check| value.check(check)))
    }
    fn references(&self, check: &mut FieldCheck<'_>) -> Result {
        self.iter()
            .enumerate()
            .try_for_each(|(index, value)| check.index(index, |check| value.references(check)))
    }
}

macro_rules! tuple_fields {
    ($($($ty:ident $index:tt),+);+ $(;)?) => {$(
        impl<$($ty: ContentField),+> ContentField for ($($ty,)+) {
            fn declares_water(path: &mut Vec<TypeId>) -> bool {
                false $(|| $ty::declares_water(path))+
            }

            fn declares_spatial(path: &mut Vec<TypeId>) -> bool {
                false $(|| $ty::declares_spatial(path))+
            }

            fn sample() -> Option<String> {
                Some(format!("({})", [$($ty::sample()?),+].join(", ")))
            }
            fn decode(input: ContentInput<'_>) -> Result<Self> {
                let shape = ContentShape::Tuple([$(stringify!($index)),+].len());
                let fields = input.fields("", shape)?;
                fields.check(shape)?;
                Ok(($(fields.indexed::<$ty>($index)?,)+))
            }
            fn check(&mut self, check: &mut FieldCheck<'_>) -> Result {
                $(check.index($index, |check| self.$index.check(check))?;)+
                Ok(())
            }
            fn references(&self, check: &mut FieldCheck<'_>) -> Result {
                $(check.index($index, |check| self.$index.references(check))?;)+
                Ok(())
            }
        }
    )+};
}

tuple_fields!(
    A 0;
    A 0, B 1;
    A 0, B 1, C 2;
    A 0, B 1, C 2, D 3;
    A 0, B 1, C 2, D 3, E 4;
    A 0, B 1, C 2, D 3, E 4, F 5;
    A 0, B 1, C 2, D 3, E 4, F 5, G 6;
    A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7;
    A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8;
    A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9;
    A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10;
    A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10, L 11;
);

impl<T: ContentType> ContentField for Id<T> {
    fn declares_water(path: &mut Vec<TypeId>) -> bool {
        T::declares_water(path)
    }

    fn declares_spatial(path: &mut Vec<TypeId>) -> bool {
        T::declares_spatial(path)
    }

    fn decode(input: ContentInput<'_>) -> Result<Self> {
        let name: String = input.parse()?;
        let id = Self::new(&name);
        if let Some(lookup) = input.lookup {
            lookup
                .spellings
                .borrow_mut()
                .insert((TypeId::of::<T>(), id.key), name);
        }
        Ok(id)
    }
    fn references(&self, check: &mut FieldCheck<'_>) -> Result {
        check.id(TypeId::of::<T>(), self.key, self.fixture_name())
    }
}

impl<N: crate::prefab::Fields + crate::Data> ContentField for crate::Prefab<N> {
    fn declares_spatial(path: &mut Vec<TypeId>) -> bool {
        N::SPATIAL || N::__spatial_content(path)
    }

    fn decode(input: ContentInput<'_>) -> Result<Self> {
        let name: String = input.parse()?;
        let names = input
            .lookup
            .ok_or_else(|| input.error("T0603", "a prefab name needs a game catalog"))?;
        Self::content_name(names.prefabs, &name).map_err(|cause| input.error("T0603", cause))
    }
}

impl ContentField for Tilemap {
    fn sample() -> Option<String> {
        Some("[\"\"]".into())
    }
    fn decode(input: ContentInput<'_>) -> Result<Self> {
        let rows: Vec<String> = input.parse()?;
        Ok(Self::from_rows(rows))
    }
    fn check(&mut self, check: &mut FieldCheck<'_>) -> Result {
        check.map(self)
    }
}

impl<T: ContentField, const N: usize> ContentField for crate::List<T, N> {
    fn declares_water(path: &mut Vec<TypeId>) -> bool {
        T::declares_water(path)
    }

    fn declares_spatial(path: &mut Vec<TypeId>) -> bool {
        T::declares_spatial(path)
    }

    fn sample() -> Option<String> {
        Some("[]".into())
    }
    fn decode(value: ContentInput<'_>) -> Result<Self> {
        let mut list = Self::new();
        for item in value.sequence()? {
            if !list.push(item) {
                return Err(value.error("T0601", format!("this list holds at most {N} entries")));
            }
        }
        Ok(list)
    }

    fn check(&mut self, check: &mut FieldCheck<'_>) -> Result {
        self.iter_mut()
            .enumerate()
            .try_for_each(|(index, item)| check.index(index, |check| item.check(check)))
    }

    fn references(&self, check: &mut FieldCheck<'_>) -> Result {
        self.iter()
            .enumerate()
            .try_for_each(|(index, item)| check.index(index, |check| item.references(check)))
    }
}
