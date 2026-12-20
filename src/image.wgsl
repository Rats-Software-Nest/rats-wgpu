// Camadas raster: um quadrilátero por imagem, já recortado na CPU.
@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var image_sampler: sampler;

struct Quad {
    // Destino em coordenadas de recorte: x0, y0, x1, y1.
    destination: vec4<f32>,
    // Região da textura: u0, v0, u1, v1.
    source: vec4<f32>,
}
@group(0) @binding(2) var<uniform> quad: Quad;

struct Vertex {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn quad_vertex(@builtin(vertex_index) index: u32) -> Vertex {
    let corners = array(
        vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0),
        vec2(0.0, 1.0), vec2(1.0, 0.0), vec2(1.0, 1.0),
    );
    let corner = corners[index];
    let position = mix(quad.destination.xy, quad.destination.zw, corner);
    let uv = mix(quad.source.xy, quad.source.zw, corner);
    return Vertex(vec4(position, 0.0, 1.0), uv);
}

// A textura é sRGB: a amostragem devolve valores lineares e filtra no espaço certo.
@fragment
fn image_srgb(input: Vertex) -> @location(0) vec4<f32> {
    return textureSample(image, image_sampler, input.uv);
}

// Superfície unorm: grava sRGB codificado, como a grade de células.
@fragment
fn image_unorm(input: Vertex) -> @location(0) vec4<f32> {
    let pixel = textureSample(image, image_sampler, input.uv);
    let rgb = select(
        1.055 * pow(pixel.rgb, vec3(1.0 / 2.4)) - 0.055,
        pixel.rgb * 12.92,
        pixel.rgb <= vec3(0.0031308),
    );
    return vec4(rgb, pixel.a);
}
