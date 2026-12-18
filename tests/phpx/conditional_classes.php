<?php

namespace Cases;

if (interface_exists(\Ds\Hashable::class)) {
    interface Hashy
    {
        public function variant(): string;
    }
} else {
    interface Hashy
    {
        public function hash(): string;
    }
}

if (!class_exists(PolyToken::class)) {
    class PolyToken
    {
        public function kind()
        {
            return 'fallback';
        }
    }
}

class ConditionalClasses implements Hashy
{
    public function hash(): string
    {
        return 'h';
    }

    public function run()
    {
        return [$this->hash(), (new PolyToken())->kind(), method_exists(Hashy::class, 'hash'), $this instanceof Hashy];
    }
}
