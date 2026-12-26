const note = (text) => parent.postMessage({ note: text }, "*");
const add = (id, name = "button") => {
  const element = document.body.appendChild(document.createElement(name));
  element.id = id;
  element.textContent = id;
  return element;
};
const report = (name, request) => request.then((result) => note(`${name}: ${JSON.stringify(result)}`), (error) => note(`${name}: ${error.message}`));

add("thread").onclick = () => report("thread", meh.open({ thread: "a thread" }));
add("link").onclick = () => report("link", meh.open({ link: "https://example.com" }));
add("prompt").onclick = () => report("prompt", meh.open({ prompt: "Fix it" }));
add("prompt-source").onclick = () => report("prompt-source", meh.open({ prompt: { text: "Fix it", source: "sentry:web" } }));
add("action").onclick = () => report("action", meh.run_action("ask", { about: { a: 1 }, confirm: "Ask it?" }));
add("copy").onclick = () => report("copy", meh.copy("copied text"));
add("refresh").onclick = () => report("refresh", meh.refresh());
add("big").onclick = () => report("big", meh.open({ at: "a".repeat(70_000) }));
const field = add("field", "input");
field.oninput = () => report("typed", meh.open({ at: field.value }));
document.addEventListener("keydown", (event) => event.key === "j" && event.preventDefault());

meh.on_render(({ at, data, theme, platform }) => {
  note(`rendered ${JSON.stringify({ at, data, theme, platform, state: meh.state })}`);
  if (data !== "by itself") return;
  report("step", meh.open({ at: 1 }));
  report("details", meh.thread_details("a thread"));
  report("save", meh.run_action("save"));
  report("refresh", meh.refresh());
  report("thread", meh.open({ thread: "a thread" }));
  report("link", meh.open({ link: "https://example.com" }));
  report("copy", meh.copy("copied text"));
  report("prompt", meh.open({ prompt: "Fix it" }));
  report("question", meh.run_action("ask", { confirm: "Ask it?" }));
});
