.pragma library

// Written by tools/generate_branding.py from the branding master; the colours follow crates/nacre-helper/src/branding.rs.
var template = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 64 64\"><defs><radialGradient id=\"nacre-pearl\" gradientUnits=\"userSpaceOnUse\" cx=\"27.31\" cy=\"38.44\" r=\"8.12\" fx=\"25.49\" fy=\"36.20\"><stop offset=\"0\" stop-color=\"@fold|primaryFixed|tertiary|0.85|0.85|primaryVivid|open@\"/><stop offset=\".5\" stop-color=\"@fold|primaryFixed|tertiary|0.85|0.35|primaryVivid|open@\"/><stop offset=\".8\" stop-color=\"@fold|secondary|primary|0.95|0.1|primaryVivid@\"/><stop offset=\"1\" stop-color=\"@fold|primary|primaryVivid|0.1|-0.25|primaryVivid@\"/></radialGradient></defs><path class=\"shaded\" d=\"M24.35 28.91L24.71 27.78L25.07 26.91L25.75 25.58L26.3 24.69L26.92 23.81L27.63 22.94L28.42 22.08L29.29 21.25L30.24 20.44L31.28 19.67L32.4 18.93L33.61 18.24L34.89 17.6L36.26 17.02L38.46 16.27L40.02 15.86L41.65 15.53L44.23 15.21L46.96 15.1L49.81 15.22L52.77 15.61L55.83 16.27L57.91 16.87L58.96 17.22L61.07 18.03L62.48 18.65L62.5 18.32L62.45 18.01L62.22 17.55L61.4 16.65L59.37 14.66L57.24 12.85L55.02 11.21L53.83 10.43L51.48 9.05L49.12 7.88L46.66 6.87L45.38 6.42L42.88 5.68L40.37 5.13L37.84 4.76L35.34 4.57L32.85 4.56L30.4 4.71L27.86 5.07L27.41 5.29L27.08 5.66L26.95 5.94L26.53 7.34L24.98 13.1L24.13 16.95L23.78 18.94L23.53 20.83L23.38 22.73L23.35 24.73L23.45 26.48L23.68 28.03L23.91 28.53Z\" fill=\"@fold|primary|primaryVivid|0.5|-0.22|primaryVivid@\" stroke=\"@fold|primary|primaryVivid|0.5|-0.22|primaryVivid@\" stroke-width=\".35\" stroke-linejoin=\"round\" fill-rule=\"evenodd\"/><path class=\"lit\" d=\"M24.15 28.78L24.55 28.98L24.96 29.05L26.68 28.73L27.97 28.64L28.66 28.66L30.02 28.84L30.77 29.01L32.06 29.46L33.23 30.03L33.81 30.39L34.93 31.24L35.89 32.2L36.17 32.4L36.61 32.55L37.13 32.52L37.44 32.39L45.09 28.1L49.73 25.57L54.11 23.31L61.84 19.49L62.07 19.32L62.29 19.06L62.44 18.75L62.5 18.41L60.09 17.4L59.03 17.01L56.93 16.34L53.83 15.58L50.81 15.1L47.9 14.89L45.11 14.92L42.47 15.18L40.78 15.47L39.17 15.84L36.9 16.54L35.48 17.1L34.14 17.71L32.89 18.39L31.71 19.11L30.62 19.87L29.61 20.67L28.69 21.5L27.85 22.36L27.1 23.24L26.11 24.57L25.56 25.47L24.87 26.82L24.5 27.7Z\" fill=\"@fold|primaryVivid|primaryFixed|0.3|0.42|primaryVivid@\" stroke=\"@fold|primaryVivid|primaryFixed|0.3|0.42|primaryVivid@\" stroke-width=\".35\" stroke-linejoin=\"round\" fill-rule=\"evenodd\"/><path class=\"shaded\" d=\"M17.49 36.2L16.67 34.98L15.94 33.59L15.33 32.04L14.84 30.33L14.51 28.46L14.39 26.97L14.39 24.86L14.54 23.2L14.82 21.49L15.24 19.73L15.82 17.93L16.29 16.71L16.83 15.48L17.45 14.25L18.14 13.02L18.91 11.78L19.76 10.55L20.69 9.34L22.29 7.49L21.91 7.17L21.46 7.02L21.17 7.01L20.84 7.08L19.07 7.86L17.99 8.4L16.06 9.5L15.07 10.13L13.29 11.41L12.39 12.13L10.78 13.55L9.97 14.35L8.55 15.91L7.84 16.78L6.61 18.44L6.01 19.36L4.98 21.12L4.2 22.67L4.08 23.07L4.09 23.44L4.22 23.84L5 24.87L8.07 28.59L10.21 30.99L11.35 32.17L12.51 33.27L13.7 34.3L14.87 35.19L16.1 36L16.48 36.21L16.76 36.28L17.1 36.29Z\" fill=\"@fold|secondary|primary|0.8|-0.22|primaryVivid@\" stroke=\"@fold|secondary|primary|0.8|-0.22|primaryVivid@\" stroke-width=\".35\" stroke-linejoin=\"round\" fill-rule=\"evenodd\"/><path class=\"lit\" d=\"M17.27 36.27L17.71 36.07L18.03 35.75L18.59 34.5L18.92 33.89L19.68 32.75L20.5 31.79L20.62 31.57L20.71 31.27L20.72 30.85L20.27 28.92L19.97 26.82L19.85 24.7L19.88 22.56L20.05 20.43L20.33 18.36L20.68 16.33L21.58 12.28L22.56 8.49L22.56 8.15L22.5 7.87L22.36 7.6L22.13 7.32L21.02 8.59L19.58 10.43L18.33 12.28L17.25 14.15L16.35 16.01L15.61 17.85L15.03 19.67L14.49 22.03L14.26 23.74L14.14 25.93L14.24 27.99L14.53 29.92L14.98 31.69L15.58 33.31L16.29 34.76Z\" fill=\"@fold|primary|primaryVivid|0.5|0.42|primaryVivid@\" stroke=\"@fold|primary|primaryVivid|0.5|0.42|primaryVivid@\" stroke-width=\".35\" stroke-linejoin=\"round\" fill-rule=\"evenodd\"/><path class=\"shaded\" d=\"M3.01 28.94L2.7 29.02L2.43 29.17L2.18 29.4L2.02 29.63L1.89 30.03L1.67 31.61L1.52 33.49L1.51 35.4L1.63 37.28L1.87 39.12L2.24 40.92L2.48 41.85L3.02 43.53L3.67 45.18L4.06 46.04L4.87 47.58L5.76 49.03L6.45 50L6.68 50.21L6.94 50.35L7.25 50.43L7.51 50.44L12.06 49.7L14.57 49.2L16.99 48.59L18.16 48.21L19.27 47.78L19.72 47.51L20 47.15L20.14 46.7L18.46 46.49L17.11 46.16L15.7 45.68L14.27 45.02L12.81 44.18L11.36 43.15L9.93 41.91L8.89 40.85L7.89 39.66L6.93 38.36L6.03 36.93L5.2 35.37L4.45 33.7L4 32.52L3.42 30.65Z\" fill=\"@fold|tertiary|secondary|0.8|-0.22|primaryVivid@\" stroke=\"@fold|tertiary|secondary|0.8|-0.22|primaryVivid@\" stroke-width=\".35\" stroke-linejoin=\"round\" fill-rule=\"evenodd\"/><path class=\"lit\" d=\"M2.79 28.98L3.21 30.71L3.8 32.59L4.49 34.36L5.27 36.01L6.13 37.53L7.06 38.93L8.05 40.21L9.08 41.37L10.14 42.41L11.59 43.6L12.69 44.37L14.17 45.22L15.62 45.88L17.05 46.37L18.42 46.7L20.09 46.91L20.13 46.44L20.03 46.03L19.26 44.94L18.59 43.78L18.07 42.52L17.67 41.08L17.39 40.64L17.08 40.41L15.85 39.86L14.31 39.01L12.91 38.09L11.51 37.03L10.1 35.81L8.86 34.62L7.7 33.43L6.51 32.12L4.05 29.27L3.77 29.08L3.45 28.96L3.15 28.93Z\" fill=\"@fold|secondary|primary|0.5|0.42|primaryVivid@\" stroke=\"@fold|secondary|primary|0.5|0.42|primaryVivid@\" stroke-width=\".35\" stroke-linejoin=\"round\" fill-rule=\"evenodd\"/><path class=\"shaded\" d=\"M11.53 54.36L11.57 54.72L11.67 54.99L11.83 55.25L12.03 55.45L13.54 56.42L15.6 57.49L17.05 58.09L18.56 58.59L20.72 59.1L22.24 59.33L23.72 59.44L25.18 59.45L26.62 59.35L28.69 59.04L30.05 58.71L31.41 58.28L33.25 57.51L34.48 56.87L35.62 56.17L36.69 55.4L38.12 54.17L39.05 53.23L39.86 52.26L40.92 50.78L41.56 49.69L42.33 48.06L42.74 46.94L43.19 45.29L43.41 44.12L43.57 42.42L43.55 40.79L43.36 39.17L43.01 37.58L42.62 36.46L42.42 36.19L42.1 35.96L41.76 35.84L41.37 35.82L39.24 36.35L38.87 36.57L38.62 36.85L38.46 37.21L38.41 37.58L38.51 39.03L38.68 40.1L38.75 41.06L38.74 42.04L38.67 43.04L38.51 44.05L38.27 45.07L37.95 46.1L37.54 47.13L37.03 48.14L36.43 49.15L35.74 50.13L34.94 51.07L34.05 51.98L33.06 52.85L31.97 53.65L30.78 54.38L28.82 55.33L27.39 55.85L26.65 56.07L25.1 56.42L24.3 56.55L22.63 56.71L21.78 56.75L20.03 56.7L19.13 56.62L17.31 56.34L16.38 56.13L14.52 55.6L13.58 55.26Z\" fill=\"@fold|tertiary|secondary|0.8|-0.22|primaryVivid@\" stroke=\"@fold|tertiary|secondary|0.8|-0.22|primaryVivid@\" stroke-width=\".35\" stroke-linejoin=\"round\" fill-rule=\"evenodd\"/><path class=\"lit\" d=\"M11.55 54.62L13.51 55.47L14.45 55.81L16.33 56.35L17.26 56.55L19.11 56.84L20.01 56.92L21.78 56.97L22.65 56.93L24.33 56.77L25.14 56.63L26.71 56.28L27.46 56.06L28.9 55.53L30.25 54.92L31.5 54.21L33.2 53.02L34.2 52.15L35.11 51.22L35.91 50.26L36.62 49.27L37.22 48.25L37.74 47.22L38.16 46.17L38.48 45.13L38.73 44.09L38.93 42.55L38.97 41.55L38.94 40.56L38.83 39.6L38.54 38.1L38.48 38.11L38.49 39.83L38.31 41.18L37.95 42.52L37.41 43.82L36.72 45L35.93 46.03L35.46 46.54L34.41 47.47L33.29 48.21L32.62 48.57L31.38 49.08L30.1 49.43L29.35 49.55L28.05 49.64L27.32 49.62L25.97 49.44L24.7 49.12L24.4 49.1L24.13 49.16L23.86 49.27L23.17 49.72L21.93 50.41L20.65 51L19.32 51.51L17.98 51.94L16.63 52.31L12.31 53.25L11.96 53.48L11.7 53.82L11.56 54.22Z\" fill=\"@fold|tertiary|secondary|0.1|0.42|primaryVivid@\" stroke=\"@fold|tertiary|secondary|0.1|0.42|primaryVivid@\" stroke-width=\".35\" stroke-linejoin=\"round\" fill-rule=\"evenodd\"/><circle class=\"pearl\" cx=\"28.01\" cy=\"39.14\" r=\"7.00\" fill=\"url(#nacre-pearl)\"/><path class=\"pearl\" d=\"M26.82 35.17L26.66 35.02L26.47 34.93L25.97 34.88L25.4 35.04L24.85 35.37L24.39 35.83L24.1 36.35L24.02 36.84L24.07 37.05L24.17 37.23L24.32 37.38L24.52 37.47L25.01 37.52L25.58 37.36L26.14 37.03L26.6 36.57L26.89 36.05L26.96 35.56L26.92 35.35Z\" fill=\"@fold|primaryFixed|tertiary|0.85|0.95|primaryVivid|open@\" fill-rule=\"evenodd\"/></svg>";

function parse(value) {
    return [1, 3, 5].map(function (i) {
        return parseInt(String(value).slice(i, i + 2), 16);
    });
}

function luminance(color) {
    var channels = color.map(function (v) {
        v /= 255;
        return v <= .04045 ? v / 12.92 : Math.pow((v + .055) / 1.055, 2.4);
    });
    return channels[0] * .2126 + channels[1] * .7152 + channels[2] * .0722;
}

function mix(a, b, t) {
    return a.map(function (v, i) {
        return Math.round(v + (b[i] - v) * t);
    });
}

function deepen(color, amount) {
    return color.map(function (v) {
        return Math.round(255 * Math.pow(v / 255, 1 + 2.1 * amount));
    });
}

// One face of the folded shell: lit toward white, or deepened in its own hue, under a luminance ceiling.
function fold(face, light, shade, onLight, open) {
    var color = light < 0 ? mix(deepen(face, -light), mix(shade, [12, 10, 16], .72), -light * .62) : mix(face, [255, 255, 255], onLight ? light / 2 : light);
    var ceiling = light < 0 ? (onLight ? .11 : .21) : onLight ? .38 : 1;
    if (open || luminance(color) <= ceiling)
        return color;
    var deep = deepen(color, 1), low = 0, high = 1;
    for (var step = 0; step < 12; step++) {
        var middle = (low + high) / 2;
        if (luminance(mix(color, deep, middle)) <= ceiling)
            high = middle;
        else
            low = middle;
    }
    return mix(color, deep, high);
}

function colored(primary, secondary, tertiary, highlight, background, foreground) {
    var roles = {
        primary: parse(primary),
        primaryVivid: parse(primary),
        secondary: parse(secondary),
        tertiary: parse(tertiary),
        primaryFixed: parse(highlight),
        onSurface: parse(foreground)
    };
    var onLight = luminance(parse(background)) > .5;
    return template.replace(/@([^@]+)@/g, function (_, token) {
        var p = token.split("|"), color;
        if (p[0] === "fold")
            color = fold(mix(roles[p[1]], roles[p[2]], Number(p[3])), Number(p[4]), roles[p[5]], onLight, p[6] === "open");
        else
            color = p.length === 1 ? roles[p[0]] : mix(roles[p[0]], roles[p[1]], Number(p[2]));
        return "#" + color.map(function (v) {
            return v.toString(16).padStart(2, "0");
        }).join("");
    });
}
