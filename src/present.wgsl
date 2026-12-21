@group(0) @binding(0) var cells: texture_2d<f32>;
// Deslocamento da grade em pixels físicos: y é a altura da barra de título rats.
@group(0) @binding(1) var<uniform> origin: vec4<f32>;

@vertex
fn fullscreen(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let triangle = array(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    return vec4(triangle[index], 0.0, 1.0);
}

fn cell_pixel(position: vec4<f32>) -> vec4<f32> {
    let point = vec2<i32>(position.xy - origin.xy);
    if any(point < vec2(0)) || any(vec2<u32>(point) >= textureDimensions(cells)) {
        return vec4(0.0, 0.0, 0.0, 1.0);
    }
    return textureLoad(cells, point, 0);
}

@fragment
fn unorm_target(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return cell_pixel(position);
}

@fragment
fn srgb_target(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    // The intermediate texture stores sRGB values in an unorm format.
    // An sRGB surface applies the forward transfer function on write.
    let pixel = cell_pixel(position);
    let rgb = select(
        pow((pixel.rgb + 0.055) / 1.055, vec3(2.4)),
        pixel.rgb / 12.92,
        pixel.rgb <= vec3(0.04045),
    );
    return vec4(rgb, pixel.a);
}
