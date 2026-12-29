(() => {
  const state = {
    mermaid: null,
    katex: null,
    html2canvas: null,
    seq: 0,
  };

  window.ArtoRenderer = {
    provideMermaid(m) {
      state.mermaid = m;
    },
    provideKatex(k) {
      state.katex = k;
    },
    provideHtml2Canvas(h) {
      state.html2canvas = h;
    },
    provideHljs() {},
  };

  const decoder = new TextDecoder("utf-8");

  function decodeBase64Utf8(b64) {
    const raw = atob(b64);
    const bytes = new Uint8Array(raw.length);
    for (let i = 0; i < raw.length; i += 1) {
      bytes[i] = raw.charCodeAt(i);
    }
    return decoder.decode(bytes);
  }

  function encodeUtf8Base64(text) {
    const bytes = new TextEncoder().encode(text);
    let binary = "";
    const step = 0x8000;
    for (let i = 0; i < bytes.length; i += step) {
      binary += String.fromCharCode.apply(null, bytes.subarray(i, i + step));
    }
    return btoa(binary);
  }

  window.__tsumugiSetCss = function (b64) {
    const el = document.getElementById("arto-css");
    if (el) {
      el.textContent = decodeBase64Utf8(b64);
    }
  };

  function post(payload) {
    if (window.ipc && typeof window.ipc.postMessage === "function") {
      window.ipc.postMessage(JSON.stringify(payload));
    }
  }

  function applyTheme(scheme, tokens) {
    document.documentElement.setAttribute("data-tsumugi-theme", scheme);
    const viewer = document.querySelector(".markdown-viewer");
    if (viewer) {
      viewer.setAttribute("data-theme", scheme);
    }
    const style = document.getElementById("tsumugi-theme");
    if (style) {
      style.textContent =
        "html .markdown-viewer.markdown-viewer,html .markdown-viewer .pele.pele{" +
        tokens +
        "}";
    }
  }

  function renderMathForMermaid(expr, fontSize) {
    if (!state.katex) {
      return null;
    }
    let html;
    try {
      html = state.katex.renderToString(expr, {
        displayMode: true,
        output: "mathml",
        throwOnError: true,
        strict: false,
        trust: false,
      });
    } catch {
      return null;
    }
    const probe = document.createElement("div");
    probe.style.cssText =
      "position:absolute;left:-9999px;visibility:hidden;display:inline-block;white-space:nowrap;";
    probe.style.fontSize = fontSize + "px";
    probe.innerHTML = html;
    document.body.append(probe);
    try {
      const math = probe.querySelector("math");
      if (!math) {
        return null;
      }
      const rect = math.getBoundingClientRect();
      return { html: math.outerHTML, width: rect.width, height: rect.height };
    } finally {
      probe.remove();
    }
  }

  function svgSize(svg, fallbackW, fallbackH) {
    const viewBox = svg.getAttribute("viewBox");
    if (viewBox) {
      const parts = viewBox.trim().split(/[\s,]+/).map(Number);
      if (parts.length === 4 && parts[2] > 0 && parts[3] > 0) {
        return { width: parts[2], height: parts[3] };
      }
    }
    if (fallbackW > 0 && fallbackH > 0) {
      return { width: fallbackW, height: fallbackH };
    }
    const box = svg.getBBox();
    if (box.width > 0 && box.height > 0) {
      return { width: box.width, height: box.height };
    }
    throw new Error("Diagram has zero size");
  }

  function rasterizeSvg(svg, dim, scale) {
    const clone = svg.cloneNode(true);
    clone.setAttribute("xmlns", "http://www.w3.org/2000/svg");
    clone.setAttribute("width", String(dim.width));
    clone.setAttribute("height", String(dim.height));
    const computed = getComputedStyle(svg);
    if (computed.fontFamily) {
      clone.style.fontFamily = computed.fontFamily;
    }
    if (computed.color) {
      clone.style.color = computed.color;
    }
    const serializer = new XMLSerializer();
    const raw = serializer.serializeToString(svg);
    const vars = new Set(raw.match(/--[a-zA-Z0-9_-]+/g) || []);
    for (const name of vars) {
      const value = computed.getPropertyValue(name).trim();
      if (value) {
        clone.style.setProperty(name, value);
      }
    }
    const serialized = serializer.serializeToString(clone);
    const src = "data:image/svg+xml;base64," + encodeUtf8Base64(serialized);
    const limit = 4096;
    const effScale = Math.min(scale, limit / Math.max(dim.width, dim.height, 1));
    const pxW = Math.max(1, Math.ceil(dim.width * effScale));
    const pxH = Math.max(1, Math.ceil(dim.height * effScale));

    return new Promise((resolve, reject) => {
      const img = new Image();
      img.onload = () => {
        try {
          const canvas = document.createElement("canvas");
          canvas.width = pxW;
          canvas.height = pxH;
          const ctx = canvas.getContext("2d");
          if (!ctx) {
            reject(new Error("Canvas 2D context unavailable"));
            return;
          }
          ctx.scale(pxW / dim.width, pxH / dim.height);
          ctx.drawImage(img, 0, 0, dim.width, dim.height);
          const url = canvas.toDataURL("image/png");
          const prefix = "data:image/png;base64,";
          if (!url.startsWith(prefix)) {
            reject(new Error("Canvas did not return PNG data"));
            return;
          }
          resolve({
            width: dim.width,
            height: dim.height,
            png: url.slice(prefix.length),
          });
        } catch (err) {
          reject(err);
        }
      };
      img.onerror = () => reject(new Error("Failed to rasterize SVG"));
      img.src = src;
    });
  }

  async function renderMermaid(stage, req) {
    if (!state.mermaid) {
      throw new Error("Mermaid bundle is not loaded");
    }
    const computed = getComputedStyle(stage);
    const fontSize = Number.parseFloat(computed.fontSize) || req.font_size || 15;
    const result = state.mermaid.render(req.source, {
      fontFamily: computed.fontFamily || undefined,
      fontSize,
      idPrefix: "mermaid-" + ++state.seq,
      autoDirection: false,
      math: renderMathForMermaid,
    });
    const parsed = new DOMParser().parseFromString(result.svg, "image/svg+xml");
    if (parsed.querySelector("parsererror")) {
      throw new Error("Mermaid produced invalid SVG");
    }
    const svg = document.importNode(parsed.documentElement, true);
    stage.replaceChildren(svg);
    if (document.fonts && document.fonts.ready) {
      await document.fonts.ready;
    }
    const dim = svgSize(svg, result.width, result.height);
    return rasterizeSvg(svg, dim, req.scale);
  }

  async function renderMath(stage, req) {
    if (!state.katex || !state.html2canvas) {
      throw new Error("KaTeX bundle is not loaded");
    }
    const displayMode = req.kind === "display_math";
    const box = document.createElement("div");
    box.style.display = "inline-block";
    box.style.background = "transparent";
    box.style.color = "var(--fgColor-default)";
    box.style.padding = displayMode ? "6px 8px" : "2px 3px";
    box.style.lineHeight = "1.2";
    stage.replaceChildren(box);
    state.katex.render(req.source, box, {
      displayMode,
      throwOnError: true,
      strict: false,
      trust: false,
    });
    if (document.fonts && document.fonts.ready) {
      await document.fonts.ready;
    }
    const rect = box.getBoundingClientRect();
    if (!(rect.width > 0 && rect.height > 0)) {
      throw new Error("Formula has zero size");
    }
    const limit = 4096;
    const effScale = Math.min(
      req.scale,
      limit / Math.max(rect.width, rect.height, 1),
    );
    const canvas = await state.html2canvas(box, {
      scale: effScale,
      backgroundColor: null,
      logging: false,
    });
    const url = canvas.toDataURL("image/png");
    const prefix = "data:image/png;base64,";
    if (!url.startsWith(prefix)) {
      throw new Error("Formula rasterizer did not return PNG data");
    }
    return {
      width: rect.width,
      height: rect.height,
      png: url.slice(prefix.length),
    };
  }

  window.__tsumugiRender = async function (b64) {
    let req;
    try {
      req = JSON.parse(decodeBase64Utf8(b64));
    } catch (err) {
      post({ id: 0, ok: false, error: "Invalid request: " + String(err) });
      return;
    }
    const stage = document.getElementById("stage");
    if (!stage) {
      post({ id: req.id, ok: false, error: "Render stage missing" });
      return;
    }
    try {
      applyTheme(req.scheme, req.tokens);
      stage.style.fontSize = req.font_size + "px";
      const out =
        req.kind === "mermaid"
          ? await renderMermaid(stage, req)
          : await renderMath(stage, req);
      post({
        id: req.id,
        ok: true,
        width: out.width,
        height: out.height,
        png: out.png,
      });
    } catch (err) {
      post({
        id: req.id,
        ok: false,
        error: err && err.message ? String(err.message) : String(err),
      });
    } finally {
      stage.replaceChildren();
    }
  };
})();
