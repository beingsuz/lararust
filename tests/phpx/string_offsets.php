<?php

namespace Cases;

class StringOffsets
{
    public function run()
    {
        $s = 'abcdefghi';
        $out = [isset($s[8]), isset($s[9]), isset($s[-1]), isset($s[-10]), isset($s['1']), isset($s['foo']), isset($s['1.0']), isset($s[1.0])];
        $out[] = $s[9] ?? 'fallback';
        $out[] = $s[2] ?? 'fallback';
        $out[] = $s[-1];
        $out[] = empty($s[9]);
        $i = 0;
        $seen = '';
        while (isset($s[$i])) {
            $seen .= $s[$i];
            $i++;
        }
        $out[] = $seen;
        return $out;
    }
}
