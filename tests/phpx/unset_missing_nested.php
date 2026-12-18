<?php

namespace Cases;

class UnsetMissingNested
{
    private array $messages = [];

    public function run()
    {
        unset($this->messages['alt']['id']);
        $local = ['a' => 1];
        unset($local['x']['y']);
        unset($local['x']);
        $deep = ['k' => ['m' => 1]];
        unset($deep['k']['m']);
        unset($deep['k']['zz']['q']);
        return [$this->messages, array_key_exists('alt', $this->messages), $local, $deep];
    }
}
