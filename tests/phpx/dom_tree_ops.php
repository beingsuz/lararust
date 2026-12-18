<?php

namespace Cases;

class DomTreeOps
{
    public function run()
    {
        $doc = new \DOMDocument();
        @$doc->loadHTML("<html>\n<head>\n<title>T</title>\n</head>\n<body>\n<div id=a class='x y'>text<b>bold</b><!--c--></div><script>var a = 1;</script>\n</body>\n</html>");
        $out = [];
        $out[] = $doc->saveHTML();
        $div = $doc->getElementById('a');
        $out[] = [$div->textContent, $div->nodeValue, $div->nodeName, $div->tagName, $div->nodeType, $div->childNodes->length, $div->localName, $div->prefix, $div->namespaceURI];
        $script = $doc->getElementsByTagName('script')->item(0);
        $out[] = [get_class($script->firstChild), $script->firstChild->nodeType, $script->firstChild->nodeName, $script->textContent];
        $kids = [];
        foreach ($doc->childNodes as $c) {
            $kids[] = [get_class($c), $c->nodeType, $c->nodeName];
        }
        $out[] = $kids;
        $dt = $doc->doctype;
        $out[] = [$dt->name, $dt->publicId, $dt->systemId, $doc->documentElement->tagName];
        $kids = [];
        foreach ($doc->documentElement->childNodes as $i => $c) {
            $kids[] = [$i, get_class($c), $c->nodeName, $c->nodeValue];
        }
        $out[] = $kids;
        $comment = $div->lastChild;
        $text = $div->firstChild;
        $out[] = [get_class($comment), $comment->nodeName, $comment->nodeValue, $comment->data, get_class($text), $text->wholeText, $text->length];
        $out[] = [$doc->nodeName, $doc->nodeType, $doc->nodeValue, $doc->encoding, $doc->version];
        $span = $doc->createElement('span', 'a &amp; b');
        $div->appendChild($span);
        $div->insertBefore($doc->createTextNode('<pre>'), $div->firstChild);
        $out[] = $doc->saveHTML($div);
        $out[] = [$span->parentNode === $div, $div->firstChild->nextSibling->nodeName, $span->previousSibling->nodeName, $span->nextSibling, $span->ownerDocument === $doc, $div->firstChild === $div->firstChild];
        $old = $div->replaceChild($doc->createElement('i'), $span);
        $out[] = [get_class($old), $old->parentNode, $doc->saveHTML($div)];
        $deep = $div->cloneNode(true);
        $shallow = $div->cloneNode();
        $out[] = [$doc->saveHTML($deep), $doc->saveHTML($shallow), $deep->parentNode];
        $div->removeChild($div->firstChild);
        $out[] = $doc->saveHTML($div);
        $div->textContent = 'new <text>';
        $out[] = [$doc->saveHTML($div), $div->childNodes->length];
        $div->nodeValue = 'nv';
        $out[] = $doc->saveHTML($div);
        $frag = $doc->createDocumentFragment();
        $frag->appendChild($doc->createElement('u'));
        $frag->appendChild($doc->createTextNode('t'));
        $div->appendChild($frag);
        $out[] = [$doc->saveHTML($div), $frag->childNodes->length];
        $list = $div->childNodes;
        $div->appendChild($doc->createElement('em'));
        $out[] = [$list->length, $list->item(3)->nodeName, $list->item(99)];
        $tags = $doc->getElementsByTagName('*');
        $names = [];
        foreach ($tags as $t) {
            $names[] = $t->nodeName;
        }
        $out[] = $names;
        $first = $div->firstChild;
        $div->appendChild($first);
        $out[] = $doc->saveHTML($div);
        try {
            $div->removeChild($doc->createElement('x'));
        } catch (\DOMException $e) {
            $out[] = [$e->getMessage(), $e->getCode()];
        }
        try {
            $div->appendChild($doc->documentElement);
        } catch (\DOMException $e) {
            $out[] = [$e->getMessage(), $e->getCode()];
        }
        $other = new \DOMDocument();
        try {
            $div->appendChild($other->createElement('x'));
        } catch (\DOMException $e) {
            $out[] = [$e->getMessage(), $e->getCode()];
        }
        $imported = $doc->importNode($other->createElement('imp', 'v'), true);
        $div->appendChild($imported);
        $standalone = new \DOMElement('solo', 'alone');
        $div->appendChild($standalone);
        $out[] = [$doc->saveHTML($div), $standalone->parentNode === $div];
        $out[] = [$div instanceof \DOMNode, $div instanceof \DOMElement, $text instanceof \DOMCharacterData, $doc instanceof \DOMNode, $div->childNodes instanceof \Countable, $div->childNodes instanceof \IteratorAggregate];
        $div->normalize();
        $t1 = $doc->createTextNode('a');
        $p = $doc->createElement('p');
        $p->appendChild($t1);
        $p->appendChild($doc->createTextNode('b'));
        $out[] = [$p->childNodes->length, $p->textContent];
        $p->normalize();
        $out[] = [$p->childNodes->length, $p->firstChild->data];
        $out[] = [$div->getNodePath(), $text->getNodePath(), $doc->documentElement->firstChild->getNodePath()];
        $out[] = [isset($div->parentNode), isset($doc->parentNode), $div->firstElementChild->nodeName, $div->childElementCount];
        return $out;
    }
}
