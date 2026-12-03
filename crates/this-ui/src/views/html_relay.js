// Trusted relay only. `page` is an escaped JSON string, never executable relay markup.
// Both frames have opaque, distinct origins. The module cannot navigate its parent.
(() => {
  const child = document.createElement('iframe');
  child.setAttribute('sandbox', sandbox);
  child.setAttribute('title', 'Module content');
  child.setAttribute('referrerpolicy', 'no-referrer');
  const url = URL.createObjectURL(new Blob([page], {type: 'text/html;charset=utf-8'}));
  addEventListener('message', event => {
    if (event.source === parent) {
      child.contentWindow.postMessage(event.data, '*');
    } else if (event.source === child.contentWindow) {
      parent.postMessage(event.data, '*');
    }
  });
  addEventListener('pagehide', () => URL.revokeObjectURL(url), {once: true});
  child.src = url;
  document.body.append(child);
})();
