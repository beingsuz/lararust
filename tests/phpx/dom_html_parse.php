<?php

namespace Cases;

class DomHtmlParse
{
    public function run()
    {
        libxml_use_internal_errors(true);
        $cases = [
            'hello',
            '<div>a</div><p>b</p>',
            "<div>a</div>\n<div>b</div>\n",
            "  <div>a</div>  text  ",
            '<b>x<p>y</p></b>',
            '<p><span>a<p>b</p></span></p>',
            '<span><div>a</span>b</div>',
            '<div><span>a</div>b',
            '<ul><li>a<li>b</ul>',
            "<table>\n<tr>\n<td>a</td>\n</tr>\n</table>",
            '<table><tr><td>a<td>b<tr><td>c</table>',
            '<title>T</title><div>x</div>',
            '<html><head><title>T</title></head><body><div>x</div></body></html>',
            '<!DOCTYPE html><html><body><p>x</p></body></html>',
            '<!-- c --><div>x</div>',
            '<div>a</div></body></html><p>after</p>',
            '<div title="a&amp;b &lt; &quot;q&quot;" data-x=\'single "dq"\' data-y="it\'s" checked disabled="disabled" class="">t &amp; &copy; &foo; &amp &#65; &#x42; é</div>',
            '<a href="/x y?a=1&b=2">l</a><img src="a b.png" alt="a b">',
            '<script>if (a < b && c) { x = "</div>"; }</script><style>p > a {}</style>',
            '<div @click="x" x-on:click="y" wire:model.live="z" :class="w" CamelAttr="v">a</div>',
            '<DIV ID="X">a</DIV>',
            '<div/><span/>t',
            '<input type="text" value="v"/><br/>',
            '<p>a<div>b</div>c</p>',
            '<livewire:counter /><x-button>hi</x-button>',
            '<svg viewBox="0 0 10 10"><path d="M0 0"/></svg>',
            '<template><div>a</div></template>',
            "<div>\n  <span>a</span>\n  <span>b</span>\n</div>",
            'a < b > c',
            '<div>a</div><script>x</script>',
            '<meta charset="utf-8"><div>é</div>',
            '<head><meta http-equiv="Content-Type" content="text/html; charset=utf-8"></head><div>é</div>',
            "<?xml encoding=\"utf-8\" ?><div>é ü 😀 “q”</div>",
            '<select><option>a<option>b</select>',
            '<dl><dt>a<dd>b<dt>c</dl>',
            '<h1>a<h2>b</h2>',
            '<form><form>x</form></form>',
            '<body class="x"><div>a</div></body>',
            '<div>a</p>b</div>',
            '<p>a</p></p>',
            '   ',
            '<div>unterminated',
            '<div class=foo id=bar>x</div>',
            '<div class="a" class="b">x</div>',
            "<pre>\n  x\n</pre>",
            "<textarea>\n<b>x</b></textarea>",
            '<!DOCTYPE html PUBLIC "-//W3C//DTD HTML 4.01//EN" "http://www.w3.org/TR/html4/strict.dtd"><div> <b>x</b> </div>',
            '<div><html lang="x"><p>a</p>',
            '<body><div><body class="z">x</body>y</div>z</body>',
            '<!DOCTYPE html><div>a</div><p>b</p>',
            '<p><listing>x',
            '<html><p>a</p></html>  <p>b</p>',
            '<html> <head> <title>t</title> </head> <body> <p>x</p> </body> </html>',
            '<p>one<p>two<p>three',
            '<div><!--x--><!----><!-->y</div>',
            '<div>&nbsp;&lt;&gt;&amp;&quot;&apos;&euro;&hellip;</div>',
            '<a name="x y" href=" javascript:void(0)">x</a><form action="/a b"></form>',
            '<p title="multi\nline">t</p>',
            "<div>\r\nwin\r\n</div>",
            '<?php echo 1; ?><div>x</div>',
            '<div>x<?pi stuff?>y</div>',
            '<ul><li></li><li>x</li></ul><dt></dt>',
        ];
        $out = [];
        foreach ($cases as $case) {
            foreach ([0, LIBXML_HTML_NOIMPLIED | LIBXML_HTML_NODEFDTD, LIBXML_HTML_NOIMPLIED, LIBXML_HTML_NODEFDTD] as $flags) {
                $doc = new \DOMDocument();
                $loaded = $doc->loadHTML($case, $flags);
                $out[] = [$loaded, $doc->saveHTML()];
            }
        }
        libxml_clear_errors();
        try {
            (new \DOMDocument())->loadHTML('');
        } catch (\ValueError $e) {
            $out[] = $e->getMessage();
        }
        return $out;
    }
}
