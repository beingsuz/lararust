<?php

namespace Lararust\Paths;

if (! function_exists('Lararust\Paths\join_parts')) {
    function join_parts($base, ...$parts)
    {
        return $base . '/' . implode('/', $parts);
    }
}
