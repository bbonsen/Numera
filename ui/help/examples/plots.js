// Function examples for the help's function pages: plotting, images, maps.
//
// Each example, <pre class="ex" data-fn="…">, shows under "Example" on that function's page; write
// data-fig="fn-…" instead when the example draws a figure, and it gets the picture too. An
// optional <pre class="out"> right after the example shows what it prints. Code is HTML in a
// template literal: write &lt; &gt; &amp; and \` \$ for < > & ` $. After a change, run
//   node scripts/help-figures.mjs
// which runs every example (each must work) and draws the pictures into ui/help/.
(window.NUMERA_FN_EXAMPLES ||= []).push(`
<pre class="ex" data-fig="fn-contour3">[X, Y] = meshgrid(-2:0.1:2);
Z = X .* exp(-X.^2 - Y.^2);
contour3(X, Y, Z, 20)
xlabel("x"); ylabel("y"); zlabel("z")
title("20 levels of x exp(-x^2 - y^2)")</pre>
`);
