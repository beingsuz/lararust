<?php

namespace Cases;

class EdgeDocument extends \DOMDocument
{
    public $label = 'custom';

    public function firstTag()
    {
        return $this->documentElement->firstChild->firstChild->nodeName;
    }
}

class DomEdge
{
    public function run()
    {
        libxml_use_internal_errors(true);
        $out = [];
        $doc = new \DOMDocument();
        $doc->loadHTML('<meta charset="utf-8"><p title="é">é ü 😀 “q”</p>');
        $p = $doc->getElementsByTagName('p')->item(0);
        $out[] = [$doc->saveHTML($p), $p->textContent, $doc->encoding, $p->getAttribute('title')];
        $doc = new \DOMDocument();
        $doc->loadHTML('<p>é</p>');
        $p = $doc->getElementsByTagName('p')->item(0);
        $out[] = [$doc->saveHTML($p), bin2hex($p->textContent), $doc->encoding];
        $xml = new \DOMDocument();
        $el = $xml->createElement('b', 'é');
        $xml->appendChild($el);
        $out[] = [$xml->saveHTML(), $xml->saveHTML($el)];
        $plain = new \DOMDocument();
        $out[] = [
            $plain->saveHTML($plain->createElement('x', 'a &amp; b')),
            $plain->saveHTML($plain->createElement('x', 'a &lt; b &#65;')),
            $plain->saveHTML($plain->createElement('x', 'a < b')),
            $plain->saveHTML($plain->createElement('x', 'a & b')),
            $plain->saveHTML($plain->createElement('x', '0')),
        ];
        $div = $plain->createElement('div');
        $div->nodeValue = 'a &amp; <b>';
        $out[] = $plain->saveHTML($div);
        $div->textContent = 'a &amp; <b>';
        $out[] = $plain->saveHTML($div);
        $edge = new EdgeDocument();
        $edge->loadHTML('<span>x</span>');
        $out[] = [get_class($edge), $edge->label, $edge->firstTag(), $edge->documentElement->ownerDocument === $edge, get_class($edge->documentElement->ownerDocument)];
        $doc = new \DOMDocument();
        $doc->loadHTML('<div id="a"><p>1</p><p>2</p><p>3</p></div>');
        $div = $doc->getElementById('a');
        $ps = $div->getElementsByTagName('p');
        $removed = [];
        while ($ps->length > 0) {
            $removed[] = $div->removeChild($ps->item(0))->textContent;
        }
        $out[] = [$removed, $doc->saveHTML($div)];
        $doc->loadHTML('<section>reloaded</section>');
        $out[] = [$doc->saveHTML(), $div->nodeName, $doc->getElementById('a')];
        $doc = new \DOMDocument();
        $doc->loadHTML('<div wire:id="1" x-data="{}"><span wire:click="go">x</span></div>');
        $xp = new \DOMXPath($doc);
        $out[] = [$xp->query('//*[@x-data]')->length, $xp->query("//span")->item(0)->getAttribute('wire:click')];
        $nodes = $xp->query('//*');
        $out[] = [$nodes->length, $nodes->item(0)->nodeName];
        $out[] = json_encode($doc->documentElement);
        $out[] = [is_object($doc->documentElement->attributes), $doc->documentElement->firstChild->attributes, $doc->createTextNode('t')->attributes];
        $frag = $doc->createDocumentFragment();
        $frag->appendXML('<b>bold</b> and <i>it</i>');
        $doc->getElementsByTagName('span')->item(0)->appendChild($frag);
        $out[] = $doc->saveHTML($doc->getElementsByTagName('div')->item(0));
        $body = $doc->getElementsByTagName('body')->item(0);
        $body->appendChild($doc->createComment(' end '));
        $body->appendChild($doc->createTextNode("\n"));
        $out[] = $doc->saveHTML();
        $doc->formatOutput = true;
        $out[] = $doc->saveHTML();
        $t = $doc->createTextNode('hello world');
        $body->appendChild($t);
        $tail = $t->splitText(5);
        $out[] = [$t->data, $tail->data, $t->nextSibling === $tail, $t->substringData(1, 3)];
        $t->appendData('!');
        $t->insertData(0, '>');
        $t->deleteData(1, 1);
        $t->replaceData(0, 1, '<<');
        $out[] = [$t->data, $t->length, $tail->wholeText];
        $wrapper = $doc->createElement('wrap');
        $wrapper->append('text', $doc->createElement('child'));
        $wrapper->prepend($doc->createElement('first'));
        $out[] = [$doc->saveHTML($wrapper), $wrapper->childElementCount, $wrapper->lastElementChild->nodeName];
        $child = $wrapper->getElementsByTagName('child')->item(0);
        $child->before('B');
        $child->after('A');
        $child->replaceWith($doc->createElement('swapped'));
        $out[] = $doc->saveHTML($wrapper);
        $wrapper->firstChild->remove();
        $out[] = [$doc->saveHTML($wrapper), $wrapper->firstElementChild->nextElementSibling, $wrapper->firstElementChild->previousElementSibling];
        $out[] = [$doc->documentElement->isConnected, $wrapper->isConnected, $doc->documentElement->parentNode === $doc, $doc->ownerDocument];
        return $out;
    }
}
