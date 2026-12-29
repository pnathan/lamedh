// Lamedh house style: the top-bar lockup and the names of the two re-dressed
// themes (see theme/lamedh.css). Runs after mdBook's own book.js.
(function () {
    "use strict";
    var NS = "http://www.w3.org/2000/svg";
    var GLYPH = "M118 98C146 82 170 68 198 52C196 110 194 180 194 236L330 236C386 236 420 266 404 300C362 352 286 404 238 472L156 472C168 464 178 454 190 442C246 392 300 340 332 296L210 296C180 296 162 286 162 262L162 112C148 106 134 101 118 98Z";
    var LEG = "M352 354C370 396 388 432 404 466C407 470 413 472 422 474L366 474C374 472 379 470 382 466C368 434 351 403 334 370Z";

    function mark() {
        var svg = document.createElementNS(NS, "svg");
        svg.setAttribute("viewBox", "104 40 332 446");
        svg.setAttribute("aria-hidden", "true");
        [["lm-glyph", GLYPH], ["lm-leg", LEG]].forEach(function (p) {
            var path = document.createElementNS(NS, "path");
            path.setAttribute("class", p[0]);
            path.setAttribute("d", p[1]);
            svg.appendChild(path);
        });
        return svg;
    }

    var title = document.querySelector(".menu-title");
    if (title && !title.querySelector(".lm-lockup")) {
        var root = typeof path_to_root === "string" ? path_to_root : "";
        var a = document.createElement("a");
        a.className = "lm-lockup";
        a.href = root + "index.html";
        a.appendChild(mark());
        var name = document.createElement("span");
        name.textContent = "Lamedh";
        a.appendChild(name);
        var sub = document.createElement("span");
        sub.className = "lm-sub";
        sub.textContent = "a Lisp 1.5 in Rust";
        a.appendChild(sub);
        title.textContent = "";
        title.appendChild(a);
    }

    var names = { rust: "Vellum", coal: "Woad" };
    Object.keys(names).forEach(function (id) {
        var b = document.getElementById(id);
        if (b && b.classList.contains("theme")) { b.textContent = names[id]; }
    });
})();
