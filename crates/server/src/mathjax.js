// Draws TeX formulas as SVG with MathJax, one request per line on stdin
// ({"tex": ..., "display": ...}) and one answer per line on stdout: the
// SVG and its width, height and vertical alignment in ex, or an error.
const { mathjax } = require("mathjax-full/js/mathjax.js");
const { TeX } = require("mathjax-full/js/input/tex.js");
const { SVG } = require("mathjax-full/js/output/svg.js");
const { liteAdaptor } = require("mathjax-full/js/adaptors/liteAdaptor.js");
const { RegisterHTMLHandler } = require("mathjax-full/js/handlers/html.js");
const { AllPackages } = require("mathjax-full/js/input/tex/AllPackages.js");
const readline = require("readline");

const adaptor = liteAdaptor();
RegisterHTMLHandler(adaptor);
const tex = new TeX({
  packages: AllPackages,
  formatError: (_, error) => {
    throw error;
  },
});
const svg = new SVG({ fontCache: "none" });
const page = mathjax.document("", { InputJax: tex, OutputJax: svg });
const ex = (value) => parseFloat(String(value || "0").replace("ex", ""));

readline.createInterface({ input: process.stdin }).on("line", (line) => {
  let answer;
  try {
    const request = JSON.parse(line);
    const node = page.convert(request.tex, { display: request.display });
    const picture = adaptor.firstChild(node);
    const style = adaptor.getAttribute(picture, "style") || "";
    const align = /vertical-align:\s*(-?[\d.]+)ex/.exec(style);
    answer = {
      svg: adaptor.outerHTML(picture),
      width: ex(adaptor.getAttribute(picture, "width")),
      height: ex(adaptor.getAttribute(picture, "height")),
      align: align ? parseFloat(align[1]) : 0,
    };
  } catch (error) {
    answer = { error: String(error && error.message ? error.message : error) };
  }
  process.stdout.write(JSON.stringify(answer) + "\n");
});
