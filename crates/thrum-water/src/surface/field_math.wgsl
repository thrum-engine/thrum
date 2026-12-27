struct Field { displacement:vec4<f32>, slope:vec4<f32>, velocity:vec4<f32>, }
// Contact is evaluated at the long-wave column once per node. The same
// weight fixes short-wave phase, releases the crest and follows the hull.
struct SurfaceField { waves: Field, contact: vec3f, shift: vec2f, }
fn add_field(a:Field,b:Field,w:f32)->Field {return Field(a.displacement+w*b.displacement,a.slope+w*b.slope,a.velocity+w*b.velocity);}
