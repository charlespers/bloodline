// A page from outside, in a small window. This goes on to it at once, after the worker knows which tab it is.
const url = URL.parse(new URLSearchParams(location.search).get("u"));
if (url && ["http:", "https:"].includes(url.protocol)) {
  const there = await chrome.runtime.sendMessage({ little: "opened", url: url.href }).catch(() => {});
  if (there !== "open") location.replace(url.href);
} else {
  document.querySelector("p").textContent = "This isn't the address of a page.";
}
