/* Progressive enhancement for The Polls. All pages work without this file;
   it adds the live clock, tally refresh, receipt polling, share and confirm. */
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

  function init() {
    initCountdowns();
    initTallyPolls();
    initReceiptPolls();
    initForms();
    initCandidateFilters();
    initShare();
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", init);
  } else {
    init();
  }
})();
