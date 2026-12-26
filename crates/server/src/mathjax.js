// Draws TeX formulas as SVG with MathJax, one request per line on stdin
// ({"tex": ..., "display": ..., "first": ...}) and one answer per line on
// stdout, after "done: ": the SVG and its height and vertical alignment in
// ex, or why there is none.
// What a formula names or defines is forgotten at the first of a text.
const { mathjax } = require("mathjax-full/js/mathjax.js");
const { TeX } = require("mathjax-full/js/input/tex.js");
const { SVG } = require("mathjax-full/js/output/svg.js");
const { liteAdaptor } = require("mathjax-full/js/adaptors/liteAdaptor.js");
const { RegisterHTMLHandler } = require("mathjax-full/js/handlers/html.js");
const { AllPackages } = require("mathjax-full/js/input/tex/AllPackages.js");
const readline = require("readline");

const adaptor = liteAdaptor();
RegisterHTMLHandler(adaptor);
// Without these two, what MathJax does not know is an error, not letters.
const lenient = ["noundefined", "noerrors"];
const packages = AllPackages.filter((name) => !lenient.includes(name));
// Commands of packages that papers use and MathJax does not have.
const macros = {
  argmax: "\\operatorname*{arg\\,max}",
  argmin: "\\operatorname*{arg\\,min}",
  norm: ["\\left\\lVert #1 \\right\\rVert", 1],
  abs: ["\\left\\lvert #1 \\right\\rvert", 1],
  mathds: ["\\mathbb{#1}", 1],
  bm: ["\\boldsymbol{#1}", 1],
};
const formatError = (_, error) => {
  throw error;
};
const page = () =>
  mathjax.document("", {
    InputJax: new TeX({ packages, macros, formatError }),
    OutputJax: new SVG({ fontCache: "none" }),
  });
// How the lines of tables are drawn, which MathJax leaves to the page: said
// in each picture, as it stands alone.
const RULES =
  "<style>[data-line],[data-frame]{stroke-width:70;fill:none}" +
  ".mjx-dashed{stroke-dasharray:140}" +
  ".mjx-dotted{stroke-linecap:round;stroke-dasharray:0,140}</style>";
const ex = (value) => parseFloat(String(value || "0").replace("ex", ""));
// The pixels in an ex, as MathJax counts them.
const EX = 8;
// Has `picture`, of a formula with a number at its side, be as wide as the
// two need, which its `style` tells, and not as the page it would stand on.
const narrow = (picture, style) => {
  const least = /min-width:\s*([\d.]+)ex/.exec(style);
  if (!least) return;
  const height = ex(adaptor.getAttribute(picture, "height"));
  const width = parseFloat(least[1]);
  const box = [0, 0, width * EX, height * EX].join(" ");
  adaptor.setAttribute(picture, "width", width + "ex");
  adaptor.setAttribute(picture, "viewBox", box);
};

let text = page();
readline.createInterface({ input: process.stdin }).on("line", (line) => {
  let answer;
  try {
    const request = JSON.parse(line);
    if (request.first) text = page();
    const node = text.convert(request.tex, { display: request.display });
    const picture = adaptor.firstChild(node);
    const style = adaptor.getAttribute(picture, "style") || "";
    narrow(picture, style);
    const align = /vertical-align:\s*(-?[\d.]+)ex/.exec(style);
    answer = {
      svg: adaptor.outerHTML(picture).replace("<g ", RULES + "<g "),
      height: ex(adaptor.getAttribute(picture, "height")),
      align: align ? parseFloat(align[1]) : 0,
    };
  } catch (error) {
    answer = { fault: String(error && error.message ? error.message : error) };
  }
  process.stdout.write("done: " + JSON.stringify(answer) + "\n");
});
