// Controls work with native input too. The bridge only drives controls and reads DOM state.
(() => {
  "use strict";
  const pick = selector => document.querySelector(selector);
  const {id, kind, source} = document.documentElement.dataset;
  const status = text => { pick("#status").textContent = text; };
  const click = (selector, handler) => { pick(selector).onclick = handler; };
  let observe = () => ({});
  let fault = "";
  window.addEventListener("error", () => { fault = "script error"; });
  window.addEventListener("unhandledrejection", () => { fault = "unhandled rejection"; });

  if (kind === "draft") {
    const draft = pick("#draft");
    function edit() {
      pick("#preview").textContent = "";
      status("Editing");
    }
    draft.oninput = edit;
    click("#edit", edit);
    click("#review", () => {
      pick("#preview").textContent = draft.value;
      status("Reviewing");
    });
    observe = () => ({draft: draft.value, preview: pick("#preview").textContent});
  }

  if (kind === "route") {
    function render() {
      const map = location.search === "?view=map";
      pick("#stop").textContent = map ? source : "Index";
      pick("#back").disabled = !map;
      status(map ? "Map" : "Index");
    }
    click("#open", event => {
      event.preventDefault();
      history.pushState({}, "", event.currentTarget.href);
      render();
    });
    click("#back", () => history.back());
    window.addEventListener("popstate", render);
    render();
    observe = () => ({heading: pick("#stop").textContent});
  }

  if (kind === "journal") {
    click("#mark", () => {
      pick("#markY").textContent = String(Math.round(window.scrollY));
      status("Marked");
    });
    click("#clear", () => {
      pick("#markY").textContent = "";
      status("Ready");
    });
    observe = () => ({
      y: Math.round(window.scrollY),
      mark: pick("#markY").textContent,
      sections: document.querySelectorAll("section").length
    });
  }

  if (kind === "filter" || kind === "sort") {
    const original = Array.from(document.querySelectorAll("li"));
    const query = pick("#query");
    if (query) {
      query.oninput = () => {
        for (const row of original) {
          row.hidden = !row.textContent.toLowerCase().includes(query.value.toLowerCase());
        }
        status("Filtered");
      };
    } else {
      click("#sort", () => {
        const sorted = original.slice().sort((a, b) => a.textContent < b.textContent ? -1 : 1);
        for (const row of sorted) pick("ul").appendChild(row);
        status("Sorted");
      });
    }
    click("#reset", () => {
      if (query) query.value = "";
      for (const row of original) {
        row.hidden = false;
        pick("ul").appendChild(row);
      }
      status("Ready");
    });
    observe = () => ({
      items: Array.from(document.querySelectorAll("li"))
        .filter(row => !row.hidden).map(row => row.textContent).join(","),
      query: query ? query.value : ""
    });
  }

  if (kind === "retry" || kind === "fetch") {
    const result = pick("#result");
    const retry = pick("#retry");
    if (retry) retry.disabled = true;
    async function load(path) {
      status("Loading");
      result.textContent = "";
      result.dataset.code = "0";
      if (retry) retry.disabled = true;
      try {
        const response = await fetch(path);
        const record = await response.json();
        result.dataset.code = String(response.status);
        result.textContent = record.value;
        status(response.ok ? "Loaded" : "Unavailable");
        if (retry) retry.disabled = response.ok;
      } catch {
        status("Network error");
      }
    }
    click("#load", () => load(retry ? "/unavailable" : "/records/" + id));
    if (retry) {
      click("#retry", () => load("/records/" + id));
    } else {
      click("#clear", () => {
        result.textContent = "";
        result.dataset.code = "0";
        status("Ready");
      });
    }
    observe = () => ({code: Number(result.dataset.code || 0), result: result.textContent});
  }

  if (kind === "timer" || kind === "transfer" || kind === "media") {
    const player = pick("#player");
    const count = pick("#count");
    let hiddenProgress = 0;
    let running = false;
    let timer;
    function update(n) {
      count.textContent = String(n);
      if (document.hidden) hiddenProgress = n;
    }
    async function transfer() {
      try {
        const response = await fetch("/chunk");
        const bytes = new Uint8Array(await response.arrayBuffer());
        if (!response.ok || bytes.length !== 4096 ||
            !bytes.every((value, i) => value === i % 256)) throw new Error("Bad block");
        if (!running) return;
        update(Number(count.textContent) + bytes.length);
        status("Receiving");
        timer = setTimeout(transfer, 500);
      } catch {
        status("Transfer error");
      }
    }
    if (player) {
      player.onplaying = () => status("Playing");
      player.ontimeupdate = () => update(Math.floor(player.currentTime * 8000));
      player.onpause = () => status("Paused");
      player.onerror = () => status("Media error");
    }
    click("#start", () => {
      if (running) return;
      running = true;
      if (kind === "timer") {
        status("Running");
        timer = setInterval(() => update(Number(count.textContent) + 1), 500);
      } else if (player) {
        player.play().catch(() => status("Playback blocked"));
      } else {
        transfer();
      }
    });
    click("#pause", () => {
      running = false;
      clearTimeout(timer);
      if (player) player.pause();
      status("Paused");
    });
    observe = () => {
      const fields = {progress: Number(count.textContent), hiddenProgress};
      if (player) {
        fields.muted = player.muted;
        fields.mediaPath = player.currentSrc ? new URL(player.currentSrc).pathname : "";
        fields.playing = !player.paused && !player.ended && !player.error && player.readyState >= 2;
      }
      return fields;
    };
  }

  if (kind === "quote") {
    const quantity = pick("#quantity");
    function total() {
      pick("#total").textContent = String(Number(pick("#rate").textContent) * Number(quantity.value));
      status("Quoted");
    }
    quantity.oninput = total;
    click("#reset", () => { quantity.value = "1"; total(); });
    observe = () => ({quantity: quantity.value, total: Number(pick("#total").textContent)});
  }

  if (kind === "seats") {
    const seats = Array.from(document.querySelectorAll("input"));
    for (const seat of seats) {
      seat.onchange = () => {
        pick("#booking").textContent = seats.filter(el => el.checked).map(el => el.value).join(",");
        status(pick("#booking").textContent ? "Selected" : "Ready");
      };
    }
    observe = () => ({seat: pick("#booking").textContent, selected: pick("#seat1").checked});
  }

  if (kind === "details") {
    const panel = pick("#panel");
    observe = () => ({open: panel.open, text: pick("#panel p").textContent});
  }

  if (kind === "canvas") {
    const context = pick("#sample").getContext("2d");
    click("#paint", () => {
      context.fillStyle = "rgb(" + source + ")";
      context.fillRect(0, 0, 400, 180);
      status("Painted");
    });
    click("#clear", () => {
      context.clearRect(0, 0, 400, 180);
      status("Ready");
    });
    observe = () => ({pixel: Array.from(context.getImageData(200, 90, 1, 1).data).join(",")});
  }

  if (kind === "map") {
    const trail = pick("#trail");
    click("#detour", () => {
      trail.setAttribute("points", "5,40 50," + source + " 95,40");
      status("Detour");
    });
    click("#reset", () => {
      trail.setAttribute("points", "5,40 95,40");
      status("Direct");
    });
    observe = () => ({points: trail.getAttribute("points")});
  }

  function read() {
    return Object.assign({
      id: document.documentElement.dataset.id,
      kind: document.documentElement.dataset.kind,
      document: Number(document.documentElement.dataset.document),
      origin: location.origin,
      path: location.pathname + location.search + location.hash,
      hidden: document.hidden,
      status: pick("#status").textContent,
      fault
    }, observe());
  }

  function step(action) {
    if (action.op === "scroll") {
      window.scrollTo(0, action.value);
    } else {
      const el = pick(action.target);
      if (!el || el.disabled) throw new Error("Unavailable control " + action.target);
      if (action.op === "input") {
        el.focus();
        el.value = action.value;
        el.dispatchEvent(new Event("input", {bubbles: true}));
      } else if (action.op === "click") {
        el.click();
      } else {
        throw new Error("Unknown operation");
      }
    }
    return read();
  }

  window.odin = {read, step};
})();
