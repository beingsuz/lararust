<?php

namespace Cases\Helpers;

function once($fn)
{
    $hasRun = false;

    return function (...$params) use ($fn, &$hasRun) {
        if ($hasRun) return 'skipped';
        $hasRun = true;
        return $fn(...$params);
    };
}

function strlen($s)
{
    return 'custom';
}
