<?php

namespace Cases;

class CtypeQuantity
{
    public function run()
    {
        $out = [];
        foreach (['abc', 'ab1', '123', '', ' ', "\t\n", 'ABC', 'aB', 'f0', '!?', "\x01"] as $s) {
            $out[] = [ctype_alnum($s), ctype_alpha($s), ctype_digit($s), ctype_lower($s), ctype_upper($s), ctype_space($s), ctype_xdigit($s), ctype_punct($s), ctype_cntrl($s), ctype_print($s), ctype_graph($s)];
        }
        foreach (['128M', '1k', '2G', '0x10', '-4K', '12'] as $q) {
            $out[] = ini_parse_quantity($q);
        }
        $out[] = fpow(2, 10);
        return $out;
    }
}
