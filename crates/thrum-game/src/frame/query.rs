//! Supply one viewer's sampling policy to an otherwise ordinary read of
//! published columns. No rule query can name a screen or take its state.
use super::{EventCursor, FrameArgument, FrameContext, standing::Showing};
use crate::{
    Entity, Pose2d, Pose3d, Result, Transform2d, Transform3d,
    rule::{
        access::Column,
        query::{
            Filter, PageRows, Query, ReadProjection, Rows, SamplePoses, Single, frame_columns,
            one_frame_row, page_query,
        },
    },
};
use thrum_core::Handle;
/// The picture a frame function's query reads.
struct Sampled<'a> {
    showing: Showing<'a>,
    /// What jumped since the last picture.
    jumped: &'a std::collections::HashSet<Entity>,
}

impl SamplePoses for Sampled<'_> {
    fn flat(&self, handle: Handle, entity: Entity) -> Option<Pose2d> {
        let mut pose = self.showing.place::<Transform2d>(handle, entity)?.pose;
        pose.cut |= !self.showing.predicts::<Transform2d>(entity) && self.jumped.contains(&entity);
        Some(pose)
    }
    fn deep(&self, handle: Handle, entity: Entity) -> Option<Pose3d> {
        let mut pose = self.showing.place::<Transform3d>(handle, entity)?.pose;
        pose.cut |= !self.showing.predicts::<Transform3d>(entity) && self.jumped.contains(&entity);
        Some(pose)
    }
}

fn on_page<T>(context: &FrameContext<'_>, read: impl FnOnce(&PageRows<'_, Sampled<'_>>) -> T) -> T {
    let looks = context.looks.borrow();
    read(&PageRows {
        tree: &context.world.hierarchy.tree,
        roster: &context.world.players.roster,
        page: context.page,
        poses: Sampled {
            showing: context.standing.showing(context.alpha, Some(&looks.poses)),
            jumped: context.pose_cuts,
        },
    })
}

impl<D, F> FrameArgument for Query<'_, D, F>
where
    D: ReadProjection,
    for<'a> D::For<'a>: ReadProjection,
    F: Filter + 'static,
{
    type Scratch = Rows<D::RowData>;
    type Item<'a> = Query<'a, D::For<'a>, F>;

    fn columns(columns: &mut Vec<Column>) {
        frame_columns::<D, F>(columns);
    }

    fn item<'a>(
        rows: &'a mut Self::Scratch,
        context: &'a FrameContext<'_>,
        _: &EventCursor,
    ) -> Result<Self::Item<'a>> {
        Ok(on_page(context, |page| page_query::<D, F>(rows, page)))
    }
}

macro_rules! frame_single {
    ($arg:ty, $item:ty, $body:expr) => {
        impl<D, F> FrameArgument for $arg
        where
            D: ReadProjection,
            for<'a> D::For<'a>: ReadProjection,
            F: Filter + 'static,
        {
            type Scratch = Rows<D::RowData>;
            type Item<'a> = $item;

            fn columns(columns: &mut Vec<Column>) {
                frame_columns::<D, F>(columns);
            }

            fn item<'a>(
                rows: &'a mut Self::Scratch,
                context: &'a FrameContext<'_>,
                _: &EventCursor,
            ) -> Result<Self::Item<'a>> {
                on_page(context, |page| $body(rows, page))
            }
        }
    };
}
frame_single!(
    Single<'_, D, F>,
    Single<'a, D::For<'a>, F>,
    |rows, context| {
        one_frame_row::<D, F>(rows, context, false).map(|row| row.expect("validated Single"))
    }
);
frame_single!(
    Option<Single<'_, D, F>>,
    Option<Single<'a, D::For<'a>, F>>,
    |rows, context| { one_frame_row::<D, F>(rows, context, true) }
);
