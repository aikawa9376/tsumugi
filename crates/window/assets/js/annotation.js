if (!stage) return;
const layer = stage.querySelector(".annotation-image");
const dimensions = stage.viewBox.baseVal;
let drag;

function position(event, element) {
    const matrix = element.getScreenCTM();
    if (!matrix) return null;
    const point = new DOMPoint(event.clientX, event.clientY).matrixTransform(matrix.inverse());
    return Number.isFinite(point.x) && Number.isFinite(point.y) ? point : null;
}

function drawing(kind, event, requireInside) {
    const point = position(event, layer);
    if (!point) return false;
    const x = point.x / dimensions.width;
    const y = point.y / dimensions.height;
    if (requireInside && (x < 0 || x > 1 || y < 0 || y > 1)) return false;
    dioxus.send({ kind, x, y });
    return true;
}

stage.addEventListener("pointerdown", event => {
    if (drag || (event.button !== 0 && event.button !== 1)) return;
    const pan = event.button === 1 || stage.dataset.pan === "true";
    if (!pan && !drawing("start", event, true)) return;
    event.preventDefault();
    stage.closest("[role=dialog]").focus({ preventScroll: true });
    drag = { id: event.pointerId, pan, at: position(event, stage) };
    stage.setPointerCapture(event.pointerId);
});
stage.addEventListener("pointermove", event => {
    if (event.pointerId !== drag?.id) return;
    if (!drag.pan) {
        drawing("move", event, false);
        return;
    }
    const at = position(event, stage);
    if (at && drag.at) dioxus.send({ kind: "pan", dx: at.x - drag.at.x, dy: at.y - drag.at.y });
    drag.at = at;
});
stage.addEventListener("pointerup", event => {
    if (event.pointerId !== drag?.id) return;
    if (!drag.pan) drawing("end", event, false);
    drag = undefined;
});
stage.addEventListener("lostpointercapture", event => {
    if (event.pointerId !== drag?.id) return;
    drag = undefined;
    dioxus.send({ kind: "cancel" });
});
stage.addEventListener("wheel", event => {
    event.preventDefault();
    if (event.deltaY !== 0 && !drag) dioxus.send({ kind: "zoom", direction: event.deltaY < 0 ? 1 : -1 });
}, { passive: false });

await new Promise(resolve => {
    const observer = new MutationObserver(() => {
        if (!stage.isConnected) {
            observer.disconnect();
            resolve();
        }
    });
    observer.observe(document.body, { childList: true, subtree: true });
});
