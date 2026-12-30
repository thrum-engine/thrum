//! A camera and a Sun pass draw the same meshes, but each culls its own member list.

use crate::{
    graph::{Access, AccessKind, FrameGraph, GraphError, ResourceDescriptor, ResourceScope},
    synthetic::mesh_arena::ArenaBuffers,
    visibility::MemberInputs,
};

pub(super) struct GeometryReads {
    mesh: [Access; 2],
    buckets: Option<BucketReads>,
}

struct BucketReads {
    members: Access,
    table: Access,
}

fn imported(
    graph: &mut FrameGraph,
    bytes: u64,
    usage: wgpu::BufferUsages,
    kind: AccessKind,
) -> Result<Access, GraphError> {
    let resource = graph.resource(
        ResourceDescriptor::Buffer { bytes, usage },
        ResourceScope::Imported { initialized: true },
    )?;
    Ok(Access::new(resource, 0..bytes, kind))
}

impl GeometryReads {
    pub(super) fn declare(
        graph: &mut FrameGraph,
        buffers: &ArenaBuffers,
        buckets: Option<MemberInputs<'_>>,
    ) -> Result<Self, GraphError> {
        use wgpu::BufferUsages as Usage;
        let mut read = |buffer: &wgpu::Buffer, usage, kind| {
            imported(
                graph,
                buffer.size(),
                usage | (buffer.usage() & Usage::BLAS_INPUT),
                kind,
            )
        };
        let mesh = [
            read(&buffers.vertices, Usage::STORAGE, AccessKind::StorageRead)?,
            read(&buffers.indices, Usage::INDEX, AccessKind::IndexRead)?,
        ];
        let buckets = match buckets {
            None => None,
            Some(inputs) => Some(BucketReads {
                members: imported(
                    graph,
                    inputs.members.size(),
                    Usage::STORAGE,
                    AccessKind::StorageRead,
                )?,
                table: imported(
                    graph,
                    inputs.table.size(),
                    Usage::UNIFORM,
                    AccessKind::UniformRead,
                )?,
            }),
        };
        Ok(Self { mesh, buckets })
    }

    /// The mesh is independent of which camera or Sun selected the instances.
    pub(super) fn mesh(&self) -> &[Access; 2] {
        &self.mesh
    }

    /// An unculled draw addresses bucket members directly. It never uses the uniform table.
    pub(super) fn direct(&self) -> impl Iterator<Item = &Access> {
        self.mesh
            .iter()
            .chain(self.buckets.as_ref().map(|b| &b.members))
    }

    /// Only compaction needs both buffers. A culled draw reads the resulting visible list.
    pub(super) fn compaction(&self) -> impl Iterator<Item = &Access> {
        self.buckets.iter().flat_map(|b| [&b.members, &b.table])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wgpu::BufferUsages as Usage;

    #[test]
    fn only_compaction_can_read_the_bucket_table() -> Result<(), GraphError> {
        let graph = &mut FrameGraph::default();
        let vertices = imported(graph, 128, Usage::STORAGE, AccessKind::StorageRead)?;
        let indices = imported(graph, 64, Usage::INDEX, AccessKind::IndexRead)?;
        let mut geometry = GeometryReads {
            mesh: [vertices, indices],
            buckets: None,
        };
        assert_eq!(geometry.direct().count(), 2);
        assert!(geometry.compaction().next().is_none());

        // Both buffers have the same size. Allocate the table first so the expected
        // roles cannot be inferred from byte counts or from the graph's slot numbers.
        let table = imported(graph, 256, Usage::UNIFORM, AccessKind::UniformRead)?;
        let members = imported(graph, 256, Usage::STORAGE, AccessKind::StorageRead)?;
        let table_id = table.resource.clone();
        let member_id = members.resource.clone();
        geometry.buckets = Some(BucketReads { members, table });
        let (vertices, indices) = (&geometry.mesh()[0].resource, &geometry.mesh()[1].resource);
        let direct: Vec<_> = geometry.direct().map(|read| &read.resource).collect();
        let cull: Vec<_> = geometry.compaction().map(|read| &read.resource).collect();
        assert_eq!(direct, [vertices, indices, &member_id]);
        assert_eq!(cull, [&member_id, &table_id]);
        Ok(())
    }
}
