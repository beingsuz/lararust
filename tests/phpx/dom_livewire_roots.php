<?php

namespace Cases;

class DomLivewireRoots
{
    private function count($html)
    {
        $dom = new \DOMDocument();
        @$dom->loadHTML($html);
        $body = $dom->getElementsByTagName('body')->item(0);
        $count = 0;
        $tags = [];
        foreach ($body->childNodes as $child) {
            if ($child->nodeType == XML_ELEMENT_NODE) {
                $tags[] = $child->tagName;
                if ($child->tagName === 'script') {
                    continue;
                }
                $count++;
            }
        }
        return [$count, $tags, $body->childNodes->length, count($body->childNodes)];
    }

    public function run()
    {
        return [
            $this->count('<div>one</div>'),
            $this->count("<div wire:id=\"abc\">\n    <span>{{ \$count }}</span>\n</div>\n"),
            $this->count('<div>a</div><div>b</div>'),
            $this->count("<div>a</div>\n<script>console.log(1)</script>\n"),
            $this->count('<section x-data="{ open: false }" @click="open = !open"><nav>x</nav></section>'),
            $this->count('<!-- comment --><div>x</div>'),
            $this->count('plain text'),
            $this->count('<livewire:child /><x-button>ok</x-button>'),
            $this->count("<table>\n<tr><td>1</td></tr>\n</table><p>after</p>"),
            $this->count('<div><p>Unclosed<div>nested</div>'),
            $this->count('<html><body><main>m</main><aside>a</aside></body></html>'),
            $this->count('<div>café ☕ — “quotes”</div>'),
            $this->count('<br><img src="x.png"><input name="q">'),
        ];
    }
}
