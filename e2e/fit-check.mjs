// Runs in the page (pass it to page.evaluate): what scrolls the page sideways, sticks out of the screen, or is cut off.
export function misfits() {
  const width = document.documentElement.clientWidth;
  const found = [];
  const name = (el) => {
    const label = el.getAttribute("aria-label") ?? el.textContent?.trim().slice(0, 40) ?? "";
    return `<${el.tagName.toLowerCase()}${el.getAttribute("role") ? ` role=${el.getAttribute("role")}` : ""}> "${label}"`;
  };
  const scrolls = (el) => {
    for (let node = el.parentElement; node && node !== document.body; node = node.parentElement) {
      const { overflowX } = getComputedStyle(node);
      if (overflowX === "auto" || overflowX === "scroll") return true;
    }
    return false;
  };
  const page = document.scrollingElement;
  if (page.scrollWidth > width + 1)
    found.push(`the page scrolls sideways (${page.scrollWidth} px wide)`);
  const reported = [];
  for (const el of document.body.querySelectorAll("*")) {
    if (reported.some((parent) => parent.contains(el))) continue;
    const style = getComputedStyle(el);
    if (style.display === "none" || style.visibility === "hidden") continue;
    const box = el.getBoundingClientRect();
    if (box.width <= 1 || box.height <= 1 || el.closest("[aria-hidden='true'], [inert]")) continue;
    if (!scrolls(el) && (box.right > width + 1 || box.left < -1)) {
      found.push(`${name(el)} reaches ${Math.round(box.left)} to ${Math.round(box.right)} px`);
      reported.push(el);
      continue;
    }
    if (
      (style.overflowX === "auto" || style.overflowX === "scroll") &&
      el.scrollWidth > el.clientWidth + 1 &&
      !el.matches("pre, code, [data-scrolls-sideways]")
    ) {
      const edge = el.getBoundingClientRect().right;
      const culprit = [...el.querySelectorAll("*")].find(
        (child) => child.getBoundingClientRect().right > edge + 1 && !child.firstElementChild,
      );
      found.push(
        `${name(el)} scrolls sideways (${el.scrollWidth} px in ${el.clientWidth} px)${culprit ? ` because of ${name(culprit)} ${culprit.className}` : ""}`,
      );
      reported.push(el);
      continue;
    }
    const cut =
      (style.overflowX === "hidden" || style.overflowX === "clip") &&
      style.textOverflow !== "ellipsis" &&
      el.scrollWidth > el.clientWidth + 1 &&
      el.textContent?.trim();
    if (cut) {
      found.push(`${name(el)} cuts off its text (${el.scrollWidth} px in ${el.clientWidth} px)`);
      reported.push(el);
    }
  }
  return found;
}
