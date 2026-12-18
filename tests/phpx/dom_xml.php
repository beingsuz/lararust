<?php

namespace Cases;

class DomXml
{
    public function run()
    {
        $cases = [
            '<root><a x="1">t</a><b/><c></c></root>',
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<root>\n  <item id=\"1\">é &amp; &lt; &gt; &quot; &apos;</item>\n  <!-- c -->\n  <![CDATA[ <raw> & ]]>\n  <?pi data?>\n</root>\n",
            '<?xml version="1.0"?><r a="x&#10;y" b="&quot;\'" c="tab	nl
x">é&#233;&#x263A;</r>',
            '<r xmlns="urn:a" xmlns:p="urn:p"><p:c p:at="1">t</p:c></r>',
            "<!DOCTYPE r><r/>",
            "<r>\r\n x \t </r>",
            "<r><a>",
            "<r></s>",
            "not xml",
            "<r/><extra/>",
            "<r a=1/>",
            "<r>&undefined;</r>",
            "<r>a & b</r>",
            "<?xml version=\"1.0\" standalone=\"yes\"?><r/>",
        ];
        libxml_use_internal_errors(true);
        libxml_clear_errors();
        $out = [];
        foreach ($cases as $case) {
            $doc = new \DOMDocument();
            $loaded = $doc->loadXML($case);
            $row = [$loaded, $doc->saveXML()];
            if ($loaded) {
                $row[] = $doc->saveXML($doc->documentElement);
                $row[] = [$doc->encoding, $doc->xmlEncoding, $doc->version, $doc->xmlVersion, $doc->standalone, $doc->documentElement->textContent, $doc->documentElement->childNodes->length, $doc->documentElement->nodeName];
            }
            $errors = [];
            foreach (libxml_get_errors() as $error) {
                $errors[] = [$error->level, $error->code, $error->message, $error->line];
            }
            libxml_clear_errors();
            $row[] = $errors;
            $out[] = $row;
        }
        $doc = new \DOMDocument('1.0', 'UTF-8');
        $root = $doc->createElement('root');
        $doc->appendChild($root);
        $root->setAttribute('a', "x\"<&>\n'é");
        $root->appendChild($doc->createTextNode("t<&>\"'é\r"));
        $root->appendChild($doc->createElement('empty'));
        $root->appendChild($doc->createComment('cm'));
        $root->appendChild($doc->createCDATASection('cd<'));
        $root->appendChild($doc->createProcessingInstruction('php', 'echo 1;'));
        $out[] = [$doc->saveXML(), $doc->saveXML($root), $doc->saveHTML(), $doc->saveXML(null, LIBXML_NOEMPTYTAG)];
        $plain = new \DOMDocument();
        $plain->appendChild($plain->createElement('x', 'é'));
        $out[] = [$plain->saveXML(), $plain->saveXML($plain->documentElement), $plain->saveHTML()];
        $plain->formatOutput = true;
        $plain->documentElement->appendChild($plain->createElement('y'));
        $out[] = $plain->saveXML();
        $pretty = new \DOMDocument();
        $pretty->preserveWhiteSpace = false;
        $pretty->loadXML("<a>\n  <b>x</b>\n  <c> </c>\n  <d><e/><f>t</f></d>\n</a>");
        $out[] = $pretty->saveXML();
        $pretty->formatOutput = true;
        $out[] = [$pretty->saveXML(), $pretty->formatOutput, $pretty->preserveWhiteSpace];
        $built = new \DOMDocument('1.0', 'utf-8');
        $built->formatOutput = true;
        $urlset = $built->createElementNS('http://www.sitemaps.org/schemas/sitemap/0.9', 'urlset');
        $built->appendChild($urlset);
        foreach (['/a', '/b?x=1&y=2'] as $loc) {
            $url = $built->createElement('url');
            $url->appendChild($built->createElement('loc', htmlspecialchars('https://example.com' . $loc)));
            $urlset->appendChild($url);
        }
        $out[] = $built->saveXML();
        $out[] = [libxml_use_internal_errors(false), libxml_use_internal_errors(true)];
        return $out;
    }
}
