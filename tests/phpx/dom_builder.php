<?php

namespace Cases;

class DomBuilder
{
    public function run()
    {
        $out = [];
        $impl = new \DOMImplementation();
        $doctype = $impl->createDocumentType('html');
        $doc = $impl->createDocument(null, '', $doctype);
        $out[] = [get_class($doc), $doc->doctype->name, $doc->doctype->publicId, $doc->documentElement, $impl->hasFeature('Core', '2.0')];
        $xhtml = 'http://www.w3.org/1999/xhtml';
        $html = $doc->createElementNS($xhtml, 'html');
        $doc->appendChild($html);
        $body = $doc->createElementNS($xhtml, 'body');
        $html->appendChild($body);
        $p = $doc->createElementNS($xhtml, 'p');
        $p->setAttribute('class', 'lead');
        $p->appendChild($doc->createTextNode('Hello & bye'));
        $body->appendChild($p);
        $br = $doc->createElementNS($xhtml, 'br');
        $body->appendChild($br);
        $svg = $doc->createElementNS('http://www.w3.org/2000/svg', 'svg');
        $svg->setAttributeNS('http://www.w3.org/2000/xmlns/', 'xmlns:xlink', 'http://www.w3.org/1999/xlink');
        $use = $doc->createElementNS('http://www.w3.org/2000/svg', 'use');
        $use->setAttributeNS('http://www.w3.org/1999/xlink', 'xlink:href', '#icon');
        $svg->appendChild($use);
        $body->appendChild($svg);
        $out[] = $doc->saveXML();
        $out[] = $doc->saveHTML();
        $out[] = [$html->namespaceURI, $p->namespaceURI, $use->namespaceURI, $p->localName, $p->nodeName, $use->getAttributeNS('http://www.w3.org/1999/xlink', 'href'), $use->hasAttributeNS('http://www.w3.org/1999/xlink', 'href')];
        $out[] = [$doc->getElementsByTagNameNS($xhtml, 'p')->length, $doc->getElementsByTagNameNS('*', 'use')->length, $doc->getElementsByTagName('p')->length];
        $xp = new \DOMXPath($doc);
        $xp->registerNamespace('h', $xhtml);
        $out[] = [$xp->query('//h:p')->length, $xp->query('//p')->length, $xp->evaluate('string(//h:p/@class)')];
        $out[] = [get_class($doc->implementation)];
        return $out;
    }
}
