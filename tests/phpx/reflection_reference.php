<?php

namespace Cases;

class ReflectionReferenceCase
{
    public function run()
    {
        $a = ['x' => 1, 2];
        try {
            \ReflectionReference::fromArrayElement($a, 'nope');
            $missing = null;
        } catch (\ReflectionException $e) {
            $missing = $e->getMessage();
        }
        return [\ReflectionReference::fromArrayElement($a, 'x'), \ReflectionReference::fromArrayElement($a, 0), $missing];
    }
}
