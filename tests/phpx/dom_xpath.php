<?php

namespace Cases;

class DomXpath
{
    private function names($list)
    {
        $out = [];
        foreach ($list as $node) {
            $out[] = $node->nodeType === XML_ELEMENT_NODE ? $node->nodeName . ($node->getAttribute('id') !== '' ? '#' . $node->getAttribute('id') : '') : [$node->nodeName, $node->nodeValue];
        }
        return $out;
    }

    public function run()
    {
        $doc = new \DOMDocument();
        @$doc->loadHTML('<div id="app" class="container main"><ul id="list"><li id="l1" class="item active">One</li><li id="l2" class="item">Two <b>2</b></li><li id="l3" data-x="3">Three</li></ul><p id="p1">Para <a href="/a" id="a1">A</a> <a href="/b" id="a2" class="ext">B</a></p><!-- note --><input id="i1" name="q" value="v"></div>');
        $xp = new \DOMXPath($doc);
        $out = [];
        foreach ([
            '//li',
            '//li[@class]',
            '//li[@class="item"]',
            "//li[contains(@class, 'active')]",
            "//*[contains(concat(' ', normalize-space(@class), ' '), ' item ')]",
            '//ul/li[2]',
            '//li[last()]',
            '//li[position() > 1]',
            '(//a)[1]',
            '//a[@href="/b"]/@id',
            '//p//text()',
            '//comment()',
            '//li[b]',
            '//li[not(@class)]',
            '/html/body/div/ul/li',
            '//div[@id="app"]/*',
            '//li[@id="l2"]/following-sibling::li',
            '//li[@id="l2"]/preceding-sibling::*',
            '//b/ancestor::*',
            '//b/..',
            "//a[starts-with(@href, '/')]",
            "//li[text()='One']",
            '//li | //a',
            '//*[@id="l1" or @id="a2"]',
            '//li[@class and @id="l1"]',
            '//input/@*',
            '//nothing',
            '//li[1]/following::a',
            '//a[1]/preceding::li[1]',
            "//li[normalize-space(.)='Two 2']",
            "//*[local-name()='input']",
        ] as $expr) {
            $out[] = [$expr, $this->names($xp->query($expr))];
        }
        $ul = $doc->getElementById('list');
        $out[] = $this->names($xp->query('li', $ul));
        $out[] = $this->names($xp->query('.//b', $ul));
        $out[] = $this->names($xp->query('./li[@id="l3"]', $ul));
        $out[] = $this->names($xp->query('../p/a', $ul));
        $out[] = [
            $xp->evaluate('count(//li)'),
            $xp->evaluate('string(//li[2])'),
            $xp->evaluate('boolean(//p)'),
            $xp->evaluate('count(//li) > 2'),
            $xp->evaluate('sum(//li/@data-x)'),
            $xp->evaluate('string-length("abc")'),
            $xp->evaluate('concat("a", "b", 1)'),
            $xp->evaluate('substring("12345", 2, 3)'),
            $xp->evaluate('substring-before("a-b", "-")'),
            $xp->evaluate('translate("abc", "ab", "AB")'),
            $xp->evaluate('1 div 2'),
            $xp->evaluate('7 mod 3'),
            $xp->evaluate('round(2.5)'),
            $xp->evaluate('floor(-1.5)'),
            $xp->evaluate('normalize-space("  a   b ")'),
            $xp->evaluate('//li[1]/@id = "l1"'),
            $xp->evaluate('number("x")'),
            $xp->evaluate('string(1 div 0)'),
            $xp->evaluate('3 - 1'),
        ];
        $list = $xp->query('//li');
        $out[] = [$list->length, count($list), $list->item(0)->textContent, get_class($list)];
        $out[] = $xp->evaluate('//li')->length;
        $xml = new \DOMDocument();
        $xml->loadXML('<feed xmlns="urn:feed" xmlns:m="urn:meta"><entry m:id="1"><title>A</title></entry><entry m:id="2"><title>B</title><m:extra>x</m:extra></entry></feed>');
        $xx = new \DOMXPath($xml);
        $xx->registerNamespace('f', 'urn:feed');
        $out[] = [
            $xx->query('//entry')->length,
            $xx->query('//f:entry')->length,
            $xx->query('//f:entry/f:title')->item(1)->textContent,
            $xx->query('//m:extra')->length,
            $xx->query('//f:entry/@m:id')->item(1)->value,
            $xx->evaluate('string(//f:entry[2]/f:title)'),
            $xx->query('//*[local-name()="title"]')->length,
        ];
        return $out;
    }
}
