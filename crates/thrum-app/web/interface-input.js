import { acceptsKeys, heldKeys } from './host-page.js';

// Canvas contacts are sent in backing pixels, against the layout that last drew.
export function mountInterfaceInput(canvas, input) {
  const keys = heldKeys();
  const mouse = new Set();
  const touches = new Set();
  canvas.style.touchAction = 'none';

  const key = event => {
    const delivery = keys.take(event);
    if (!delivery) return;
    const { down, accepted } = delivery;
    if (accepted && !event.metaKey && !event.ctrlKey && !event.altKey) event.preventDefault();
    input.key(event.code, down, event.repeat, event.shiftKey, performance.now());
  };
  window.addEventListener('keydown', key);
  window.addEventListener('keyup', key);

  function point(event) {
    const rect = canvas.getBoundingClientRect();
    return new Float64Array([
      (event.clientX - rect.left) * canvas.width / rect.width,
      (event.clientY - rect.top) * canvas.height / rect.height,
    ]);
  }

  canvas.addEventListener('mousedown', event => {
    mouse.add(event.button);
    input.pointer('mouse', 'down', event.button, point(event), performance.now());
  });
  window.addEventListener('mouseup', event => {
    if (mouse.delete(event.button)) {
      input.pointer('mouse', 'up', event.button, point(event), performance.now());
    }
  });
  window.addEventListener('mousemove', event => {
    if (mouse.size > 0) {
      for (const button of mouse) input.pointer('mouse', 'move', button, point(event), performance.now());
    } else if (event.target === canvas) {
      input.pointer('mouse', 'hover', 0, point(event), performance.now());
    }
  });
  canvas.addEventListener('contextmenu', event => event.preventDefault());

  for (const [type, phase] of [
    ['pointerdown', 'down'], ['pointermove', 'move'], ['pointerup', 'up'],
    ['pointercancel', 'cancel'], ['lostpointercapture', 'cancel'],
  ]) {
    canvas.addEventListener(type, event => {
      if (event.pointerType === 'mouse') return;
      if (event.cancelable) event.preventDefault();
      if (phase === 'down') {
        canvas.setPointerCapture(event.pointerId);
        touches.add(event.pointerId);
      } else if (!touches.has(event.pointerId)) {
        return;
      }
      if (phase === 'up' || phase === 'cancel') touches.delete(event.pointerId);
      input.pointer(event.pointerType, phase, event.pointerId, point(event), performance.now());
    });
  }

  window.addEventListener('paste', event => {
    if (!acceptsKeys(event)) return;
    const text = event.clipboardData?.getData('text/plain');
    if (text && input.text) {
      event.preventDefault();
      input.text?.(text, true, performance.now());
    }
  });
  const fragment = () => {
    const value = location.hash.slice(1);
    if (value) {
      try {
        input.text?.(decodeURIComponent(value), false, performance.now());
      } catch (error) {
        if (!(error instanceof URIError)) throw error;
      }
    }
  };
  window.addEventListener('hashchange', fragment);
  fragment();

  function interrupt() {
    keys.clear();
    mouse.clear();
    touches.clear();
    input.interrupt(performance.now());
  }
  window.addEventListener('blur', interrupt);
  document.addEventListener('visibilitychange', () => { if (document.hidden) interrupt(); });
  document.addEventListener('focusin', event => { if (!acceptsKeys(event)) interrupt(); });
  return { interrupt };
}
