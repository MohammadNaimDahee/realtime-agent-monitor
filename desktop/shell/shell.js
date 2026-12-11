// Called from Rust (with a JSON-encoded string) when the monitor could not be started.
// textContent only: the message is never parsed as HTML.
window.showError = (message) => {
  document.getElementById("status").hidden = true;
  const el = document.getElementById("error");
  el.textContent = String(message);
  el.hidden = false;
};
