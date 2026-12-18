<?php

namespace Cases;

class DomAttributes
{
    public function run()
    {
        $doc = new \DOMDocument();
        @$doc->loadHTML('<div id="root" class="card big" data-x=\'say "hi"\' hidden><a href="/a b?x=1&y=2" title="t">link</a><input type="checkbox" checked></div>');
        $div = $doc->getElementById('root');
        $out = [];
        $out[] = [$div->getAttribute('class'), $div->getAttribute('missing'), $div->hasAttribute('hidden'), $div->hasAttribute('HIDDEN')];
        $out[] = [$div->attributes->length, count($div->attributes), $div->attributes->item(1)->name, $div->attributes->getNamedItem('data-x')->value];
        $names = [];
        foreach ($div->attributes as $name => $attr) {
            $names[] = [$name, $attr->nodeName, $attr->nodeValue, $attr->nodeType, $attr->ownerElement->tagName];
        }
        $out[] = $names;
        $div->setAttribute('class', 'card small');
        $div->setAttribute('wire:key', 'k-1');
        $div->setAttribute('x-data', '{ "a": \'b\' }');
        $div->setAttribute('data-empty', '');
        $removed = $div->removeAttribute('hidden');
        $missing = $div->removeAttribute('nope');
        $out[] = [$removed, $missing, $div->getAttribute('wire:key')];
        $out[] = $doc->saveHTML($div);
        $attr = $div->getAttributeNode('class');
        $attr->value = 'replaced';
        $out[] = [$div->getAttribute('class'), $attr->name, $attr->textContent, $attr->parentNode, $div->getAttributeNode('nope')];
        $a = $doc->getElementsByTagName('a')->item(0);
        $a->setAttribute('href', 'https://example.com/path with space/?q=a b&r=<x>');
        $a->setAttribute('target', '_blank');
        $out[] = $doc->saveHTML($a);
        $input = $doc->getElementsByTagName('input')->item(0);
        $input->setAttribute('checked', 'checked');
        $input->setAttribute('disabled', 'yes');
        $input->setAttribute('value', 'a<b>&"c\'');
        $out[] = $doc->saveHTML($input);
        $new = $doc->createAttribute('data-new');
        $new->value = 'nv';
        $div->setAttributeNode($new);
        $out[] = [$div->getAttribute('data-new'), $div->hasAttributes(), $a->hasAttributes(), $doc->createElement('b')->hasAttributes()];
        $div->removeAttributeNode($new);
        $out[] = $doc->saveHTML();
        $el = $doc->createElement('span');
        $el->setAttribute('id', 'later');
        $doc->getElementsByTagName('body')->item(0)->appendChild($el);
        $out[] = [$doc->getElementById('later') === $el, $doc->getElementById('root') === $div];
        try {
            $div->setAttribute('bad name', 'x');
            $out[] = 'no exception';
        } catch (\DOMException $e) {
            $out[] = [get_class($e), $e->getMessage(), $e->getCode()];
        }
        return $out;
    }
}
