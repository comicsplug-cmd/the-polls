
(function () {
  "use strict";

  function pad(value) { return String(value).padStart(2, "0"); }

  function formatDuration(ms) {
    var total = Math.max(0, Math.floor(ms / 1000));
    var days = Math.floor(total / 86400);
    var hours = Math.floor((total % 86400) / 3600);
    var minutes = Math.floor((total % 3600) / 60);
    var seconds = total % 60;
    var clock = pad(hours) + ":" + pad(minutes) + ":" + pad(seconds);
    return days > 0 ? days + "d " + clock : clock;
  }

  function initCountdowns() {
    document.querySelectorAll("[data-countdown]").forEach(function (node) {
      if (node.getAttribute("data-demo") === "true") return;
      var openAt = Number(node.getAttribute("data-open")) * 1000;
      var closeAt = Number(node.getAttribute("data-close")) * 1000;
      var isOpen = node.getAttribute("data-is-open") === "true";
      var serverNow = Number(node.getAttribute("data-server-now")) * 1000;
      var offset = Number.isFinite(serverNow) ? serverNow - Date.now() : 0;
      function tick() {
        var now = Date.now() + offset;
        var text;
        var cls = "countdown";
        if (isOpen && now <= closeAt) {
          var remaining = closeAt - now;
          text = "Closes in " + formatDuration(remaining);
          if (remaining < 3600000) cls += " is-soon";
        } else if (now < openAt) {
          text = "Opens in " + formatDuration(openAt - now);
        } else {
          text = "Poll closed";
          cls += " is-closed";
        }
        node.textContent = text;
        node.className = cls;
      }
      tick();
      window.setInterval(tick, 1000);
    });
  }

  function replaceFragment(node, html) {
    var template = document.createElement("template");
    template.innerHTML = html.trim();
    var next = template.content.firstElementChild;
    if (!next) return null;
    node.replaceWith(next);
    return next;
  }

  function initTallyPolls() {
    document.querySelectorAll("[data-tally-poll]").forEach(function (node) {
      var url = node.getAttribute("data-url");
      var interval = Number(node.getAttribute("data-interval") || "30000");
      if (!url) return;
      window.setInterval(function () {
        if (document.hidden) return;
        fetch(url, { cache: "no-store" })
          .then(function (response) { return response.ok ? response.text() : Promise.reject(); })
          .then(function (html) {
            var next = replaceFragment(node, html);
            if (next) node = next;
          })
          .catch(function () {});
      }, interval);
    });
  }

  function initReceiptPolls() {
    document.querySelectorAll("[data-receipt-poll]").forEach(function (node) {
      if (node.getAttribute("data-terminal") === "true") return;
      var url = node.getAttribute("data-url");
      if (!url) return;
      var started = Date.now();
      var failures = 0;
      function showNote(selector) {
        var note = node.querySelector(selector);
        if (note) note.hidden = false;
      }
      function schedule() {
        var elapsed = Date.now() - started;
        if (elapsed >= 15 * 60 * 1000) { showNote("[data-stalled-note]"); return; }
        window.setTimeout(load, elapsed >= 2 * 60 * 1000 ? 60000 : 8000);
      }
      function load() {
        fetch(url, { cache: "no-store" })
          .then(function (response) { if (!response.ok) throw new Error("bad status"); return response.text(); })
          .then(function (html) {
            failures = 0;
            var next = replaceFragment(node, html);
            if (!next) { schedule(); return; }
            node = next;
            if (node.getAttribute("data-terminal") !== "true") schedule();
          })
          .catch(function () {
            failures += 1;
            if (failures >= 4) { showNote("[data-unavailable-note]"); return; }
            schedule();
          });
      }
      schedule();
    });
  }

  function initForms() {
    document.addEventListener("submit", function (event) {
      var form = event.target;
      if (!(form instanceof HTMLFormElement)) return;
      var message = form.getAttribute("data-confirm");
      if (message && !window.confirm(message)) { event.preventDefault(); return; }
      var label = form.getAttribute("data-busy-label");
      if (label) {
        var button = form.querySelector("button[type=submit], button:not([type])");
        if (button) {
          window.setTimeout(function () { button.disabled = true; button.textContent = label; }, 0);
        }
      }
    }, true);
  }

  function initCandidateFilters() {
    document.querySelectorAll("[data-candidate-filter]").forEach(function (input) {
      var list = document.getElementById(input.getAttribute("data-candidate-filter"));
      if (!list) return;
      var items = list.querySelectorAll("[data-candidate]");
      var count = document.querySelector("[data-candidate-count]");
      var empty = document.getElementById(list.id + "-empty");
      function apply() {
        var query = input.value.trim().toLowerCase();
        var shown = 0;
        items.forEach(function (item) {
          var match = !query || item.getAttribute("data-candidate").toLowerCase().indexOf(query) !== -1;
          item.hidden = !match;
          if (match) shown += 1;
        });
        if (count) count.textContent = shown + " of " + items.length;
        if (empty) empty.hidden = shown !== 0;
      }
      input.addEventListener("input", apply);
      apply();
    });
  }

  function copyText(text, done) {
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(function () { done("Copied to clipboard."); }).catch(function () { done("Could not copy; select the text manually."); });
    } else {
      done("Copying is not available in this browser.");
    }
  }

  function initShare() {
    document.querySelectorAll("[data-share]").forEach(function (button) {
      button.addEventListener("click", function () {
        var text = button.getAttribute("data-share-text") || "";
        var note = document.querySelector("[data-share-note]");
        function done(message) { if (note) note.textContent = message; }
        if (navigator.share) {
          navigator.share({ title: button.getAttribute("data-share-title") || document.title, text: text })
            .then(function () { done("Shared."); })
            .catch(function (error) { if (!error || error.name !== "AbortError") copyText(text, done); });
          return;
        }
        copyText(text, done);
      });
    });
  }


  function wrapCanvasText(ctx, text, maxWidth) {
    var words = String(text).split(/\s+/);
    var lines = [];
    var line = "";
    words.forEach(function (word) {
      var candidate = line ? line + " " + word : word;
      if (ctx.measureText(candidate).width > maxWidth && line) {
        lines.push(line);
        line = word;
      } else {
        line = candidate;
      }
    });
    if (line) lines.push(line);
    return lines;
  }

  function drawNotInecWatermark(ctx, width, height, color, alpha) {
    ctx.save();
    ctx.globalAlpha = alpha;
    ctx.fillStyle = color;
    ctx.font = "900 16px ui-monospace, SFMono-Regular, Menlo, Consolas, monospace";
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.translate(width / 2, height / 2);
    ctx.rotate(-Math.PI / 9);
    ctx.translate(-width / 2, -height / 2);
    for (var y = -height * 0.25; y < height * 1.3; y += 62) {
      for (var x = -width * 0.35; x < width * 1.35; x += 150) {
        ctx.fillText("NOT INEC", x, y);
      }
    }
    ctx.restore();
  }

  function exportTallyImage(section, button) {
    var note = section.querySelector("[data-export-note]");
    var title = section.getAttribute("data-export-title") || "The Polls result";
    var total = Number(section.getAttribute("data-export-total") || "0");
    var updated = Number(section.getAttribute("data-export-updated") || "0");
    var url = section.getAttribute("data-export-url") || "";
    var rows = Array.prototype.map.call(section.querySelectorAll(".tally-row"), function (row) {
      return {
        party: row.getAttribute("data-party") || "",
        name: row.getAttribute("data-name") || "",
        total: Number(row.getAttribute("data-total") || "0"),
        share: Number(row.getAttribute("data-share") || "0")
      };
    });
    var sans = 'ui-sans-serif, system-ui, -apple-system, "Segoe UI", Roboto, Arial, sans-serif';
    var mono = 'ui-monospace, SFMono-Regular, Menlo, Consolas, "Liberation Mono", monospace';
    var width = 1080;
    var rowHeight = 86;
    var headerHeight = 196;
    var titleHeight = 210;
    var rowsHeight = Math.max(1, rows.length) * rowHeight;
    var footerHeight = 300;
    var height = headerHeight + titleHeight + 120 + rowsHeight + footerHeight;
    var canvas = document.createElement("canvas");
    canvas.width = width;
    canvas.height = height;
    var ctx = canvas.getContext("2d");
    if (!ctx) {
      if (note) note.textContent = "This browser cannot render an image. Try a newer browser.";
      return;
    }
    
    ctx.fillStyle = "#f5f1e4";
    ctx.fillRect(0, 0, width, height);
    drawNotInecWatermark(ctx, width, height, "#07301f", 0.09);

    
    ctx.fillStyle = "#07301f";
    ctx.fillRect(0, 0, width, headerHeight);
    ctx.fillStyle = "#f0b84b";
    ctx.fillRect(0, headerHeight - 10, width, 10);
    ctx.textBaseline = "alphabetic";
    ctx.textAlign = "left";
    ctx.fillStyle = "#ffffff";
    ctx.font = "900 44px " + sans;
    ctx.fillText("THE POLLS", 64, 96);
    ctx.fillStyle = "#f0b84b";
    ctx.font = "700 18px " + mono;
    ctx.fillText("INDEPENDENT PUBLIC MOCK POLL", 64, 132);
    ctx.textAlign = "right";
    ctx.fillStyle = "#f0b84b";
    ctx.font = "900 34px " + sans;
    ctx.fillText("NOT INEC", width - 64, 98);
    ctx.fillStyle = "#c3d2c0";
    ctx.font = "700 16px " + mono;
    ctx.fillText("UNOFFICIAL RESULT", width - 64, 130);

    
    var y = headerHeight + 70;
    ctx.textAlign = "left";
    ctx.fillStyle = "#12231b";
    ctx.font = "900 46px " + sans;
    var titleLines = wrapCanvasText(ctx, title, width - 128);
    titleLines.slice(0, 3).forEach(function (line) {
      ctx.fillText(line, 64, y);
      y += 54;
    });
    y += 10;
    ctx.fillStyle = "#9a5b00";
    ctx.font = "900 20px " + mono;
    ctx.fillText("MOCK POLL · NOT AN INEC RESULT · NOT A SCIENTIFIC POLL", 64, y);
    y += 56;

    
    ctx.fillStyle = "#12231b";
    ctx.font = "900 72px " + sans;
    ctx.fillText(total.toLocaleString("en-NG"), 64, y + 60);
    var numberWidth = ctx.measureText(total.toLocaleString("en-NG")).width;
    ctx.fillStyle = "#43564a";
    ctx.font = "700 20px " + mono;
    ctx.fillText("COUNTED BALLOTS", 64 + numberWidth + 20, y + 46);
    y += 128;

    
    if (!rows.length) {
      ctx.fillStyle = "#43564a";
      ctx.font = "600 26px " + sans;
      ctx.fillText("No ballots counted yet.", 64, y + 20);
      y += rowHeight;
    } else {
      var maxTotal = rows.reduce(function (max, row) { return Math.max(max, row.total); }, 1);
      rows.forEach(function (row) {
        
        ctx.fillStyle = "#07301f";
        ctx.fillRect(64, y - 24, 78, 32);
        ctx.fillStyle = "#ffffff";
        ctx.font = "700 17px " + mono;
        ctx.textAlign = "center";
        ctx.fillText(row.party.slice(0, 8), 64 + 39, y - 2);
        ctx.textAlign = "left";
        
        ctx.fillStyle = "#12231b";
        ctx.font = "700 25px " + sans;
        ctx.fillText(row.name, 162, y, width - 162 - 230);
        
        ctx.textAlign = "right";
        ctx.fillStyle = "#12231b";
        ctx.font = "700 25px " + mono;
        ctx.fillText(row.total.toLocaleString("en-NG"), width - 64, y);
        ctx.fillStyle = "#43564a";
        ctx.font = "700 19px " + mono;
        ctx.fillText(row.share.toFixed(1) + "%", width - 64, y + 26);
        
        var barY = y + 40;
        ctx.fillStyle = "#dde3d2";
        ctx.fillRect(162, barY, width - 162 - 64, 10);
        ctx.fillStyle = row.total === maxTotal && total > 0 ? "#c8871a" : "#0d5138";
        ctx.fillRect(162, barY, Math.max(0, Math.min(1, row.share / 100)) * (width - 162 - 64), 10);
        ctx.textAlign = "left";
        y += rowHeight;
      });
    }

    
    var footerTop = height - footerHeight;
    ctx.fillStyle = "#07301f";
    ctx.fillRect(0, footerTop, width, footerHeight);
    ctx.fillStyle = "#f0b84b";
    ctx.fillRect(0, footerTop, width, 8);
    ctx.fillStyle = "#ffffff";
    ctx.font = "900 22px " + sans;
    ctx.fillText("THIS IS NOT INEC.", 64, footerTop + 58);
    ctx.fillStyle = "#e6eee6";
    ctx.font = "500 20px " + sans;
    var disclaimer = "The Polls is an independent mock poll. It is not INEC, not an official election, and not a scientific poll. Results reflect only verified paid ballots from a self-selected group and are not representative.";
    var lines = wrapCanvasText(ctx, disclaimer, width - 128);
    var fy = footerTop + 96;
    lines.forEach(function (line) {
      ctx.fillText(line, 64, fy);
      fy += 28;
    });
    ctx.fillStyle = "#c3d2c0";
    ctx.font = "600 17px " + mono;
    var stamp = updated ? "Count updated " + new Date(updated * 1000).toLocaleString("en-NG", { timeZone: "Africa/Lagos" }) + " WAT" : "No ballots counted yet";
    ctx.fillText(stamp, 64, footerTop + 232);
    if (url) ctx.fillText(url.replace(/^https?:\/\//, ""), 64, footerTop + 260);
    ctx.textAlign = "right";
    ctx.fillStyle = "#f0b84b";
    ctx.font = "900 24px " + mono;
    ctx.fillText("NOT INEC", width - 64, footerTop + 260);
    ctx.textAlign = "left";

    
    drawNotInecWatermark(ctx, width, height, "#07301f", 0.045);

    var slug = url ? url.replace(/\/+$/, "").split("/").pop() : "result";
    function download(blob) {
      var link = document.createElement("a");
      var objectUrl = URL.createObjectURL(blob);
      link.href = objectUrl;
      link.download = "the-polls-" + slug + "-not-inec.png";
      document.body.appendChild(link);
      link.click();
      link.remove();
      window.setTimeout(function () { URL.revokeObjectURL(objectUrl); }, 4000);
      if (note) note.textContent = "Result image saved with the NOT INEC disclaimer.";
    }
    if (canvas.toBlob) {
      canvas.toBlob(function (blob) {
        if (blob) download(blob);
        else if (note) note.textContent = "Could not create the image in this browser.";
      }, "image/png");
    } else {
      if (note) note.textContent = "This browser cannot export an image. Try a newer browser.";
    }
  }

  function initTallyExport() {
    document.addEventListener("click", function (event) {
      var target = event.target;
      if (!target || !target.closest) return;
      var button = target.closest("[data-export-button]");
      if (!button) return;
      var section = button.closest("[data-export-tally]");
      if (section) exportTallyImage(section, button);
    });
  }


  function initRaceFilters() {
    document.querySelectorAll("[data-race-filter]").forEach(function (input) {
      var id = input.getAttribute("data-race-filter");
      var root = document.querySelector('[data-race-directory="' + id + '"]');
      if (!root) return;
      var count = root.querySelector('[data-race-count="' + id + '"]');
      var original = count ? count.textContent : "";
      var rows = Array.prototype.slice.call(root.querySelectorAll("[data-race-row]"));
      var groups = Array.prototype.slice.call(root.querySelectorAll("[data-race-group]"));
      function apply() {
        var query = input.value.trim().toLowerCase();
        var shown = 0;
        groups.forEach(function (group) {
          var matches = 0;
          group.querySelectorAll("[data-race-row]").forEach(function (row) {
            var text = row.getAttribute("data-race-row") || "";
            var match = !query || text.indexOf(query) !== -1;
            row.hidden = !match;
            if (match) matches += 1;
          });
          group.hidden = Boolean(query) && matches === 0;
          if (query && matches > 0) group.open = true;
          shown += matches;
        });
        if (count) {
          count.textContent = query
            ? shown + " of " + rows.length + " races match \u201c" + input.value.trim() + "\u201d."
            : original;
        }
      }
      input.addEventListener("input", apply);
      apply();
    });
  }

  function initAnalytics() {
    var path = window.location.pathname || "/";
    if (path === "/admin" || path.indexOf("/admin/") === 0) return;
    var meta = document.querySelector('meta[name="ga-measurement-id"]');
    var id = meta ? meta.getAttribute("content") || "" : "";
    if (!/^G-[A-Z0-9]+$/.test(id) || typeof URL !== "function") return;

    window.dataLayer = window.dataLayer || [];
    window.gtag = window.gtag || function () { window.dataLayer.push(arguments); };
    window.gtag("js", new Date());
    window.gtag("config", id, { send_page_view: false });

    function cleanLocation() {
      var u = new URL(window.location.href);
      u.searchParams.delete("reference");
      u.searchParams.delete("trxref");
      return u;
    }
    var current = cleanLocation();
    window.gtag("event", "page_view", {
      page_title: document.title,
      page_location: current.toString(),
      page_path: current.pathname + current.search
    });

    document.addEventListener("click", function (event) {
      var target = event.target;
      if (!target || !target.closest) return;
      var link = target.closest('a[href^="https://checkout.paystack.com/"]');
      if (!link) return;
      window.gtag("event", "begin_checkout", { transport_type: "beacon" });
    });

    var script = document.createElement("script");
    script.async = true;
    script.src = "https://www.googletagmanager.com/gtag/js?id=" + encodeURIComponent(id);
    document.head.appendChild(script);
  }

  function init() {
    initCountdowns();
    initTallyPolls();
    initReceiptPolls();
    initForms();
    initCandidateFilters();
    initShare();
    initTallyExport();
    initRaceFilters();
    initAnalytics();
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", init);
  } else {
    init();
  }
})();
