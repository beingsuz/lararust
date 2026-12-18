<?php

namespace Cases;

class ForeachNullItems
{
    public function run()
    {
        $domains = [];
        $seen = [];
        foreach ((empty($domains) ? [null] : $domains) as $domain) {
            $seen[] = $domain;
        }
        foreach ([null, null] as $k => $v) {
            $seen[] = $k;
        }
        $n = 0;
        foreach ([null] as $x) {
            $n++;
        }
        return [$seen, $n, count([null]), [null]];
    }
}
