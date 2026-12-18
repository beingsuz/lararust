<?php

namespace Cases;

class DomErrorsInternal
{
    public function run()
    {
        $previous = libxml_use_internal_errors(true);
        libxml_clear_errors();
        $doc = new \DOMDocument();
        $loaded = $doc->loadHTML("<section>\n<x-foo>a</x-foo></p>\n<div a=1 a=2 @x=1>&foo &bar; &#xZZ;</span></div>");
        $errors = [];
        foreach (libxml_get_errors() as $error) {
            $errors[] = [get_class($error), $error->level, $error->code, $error->message, $error->line, $error->file];
        }
        $last = libxml_get_last_error();
        libxml_clear_errors();
        $after = libxml_get_errors();
        $cleared = libxml_get_last_error();
        libxml_use_internal_errors($previous);
        return [$previous, $loaded, $errors, $last->message, $after, $cleared];
    }
}

class DomErrorsWarning
{
    public function run()
    {
        libxml_use_internal_errors(false);
        $doc = new \DOMDocument();
        $doc->loadHTML("<div>\n<nav>x</nav></div>");
        return 'unreachable';
    }
}

class DomErrorsXmlWarning
{
    public function run()
    {
        libxml_use_internal_errors(false);
        $doc = new \DOMDocument();
        $doc->loadXML('<a><b></a>');
        return 'unreachable';
    }
}

class DomErrorsSilenced
{
    public function run()
    {
        libxml_use_internal_errors(false);
        $doc = new \DOMDocument();
        @$doc->loadHTML('<main><article>x</article></main>');
        $quiet = new \DOMDocument();
        $flagged = $quiet->loadHTML('<div>ok</div>', LIBXML_NOERROR);
        return [$doc->saveHTML(), $flagged, $quiet->saveHTML()];
    }
}
