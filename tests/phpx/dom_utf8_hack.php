<?php

namespace Cases;

class DomUtf8Hack
{
    private function clean($html, $flags)
    {
        $dom = new \DOMDocument();
        libxml_use_internal_errors(true);
        $dom->loadHTML('<?xml encoding="utf-8" ?>' . $html, $flags);
        libxml_clear_errors();
        foreach ($dom->childNodes as $item) {
            if ($item->nodeType == XML_PI_NODE) {
                $dom->removeChild($item);
            }
        }
        $dom->encoding = 'UTF-8';
        $links = [];
        foreach ($dom->getElementsByTagName('a') as $a) {
            $a->setAttribute('rel', 'nofollow');
            $links[] = $a->getAttribute('href');
        }
        $top = [];
        foreach ($dom->childNodes as $child) {
            $top[] = $child->nodeName;
        }
        return [$dom->saveHTML(), $links, $top, $dom->encoding];
    }

    public function run()
    {
        $html = '<p>Grüße <a href="https://ex.com/ä?q=1">link</a></p><p>Ünïcödé ✓</p>';
        return [
            $this->clean($html, LIBXML_HTML_NOIMPLIED | LIBXML_HTML_NODEFDTD),
            $this->clean($html, 0),
            $this->clean('<div>only</div>', LIBXML_HTML_NOIMPLIED | LIBXML_HTML_NODEFDTD),
        ];
    }
}
