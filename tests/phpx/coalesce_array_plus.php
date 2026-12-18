<?php

namespace Cases;

class CatalogueLike
{
    public const INTL_DOMAIN_SUFFIX = '+intl-icu';
    private array $messages = [];

    public function add(array $messages, string $domain = 'messages')
    {
        $this->messages[$domain] ??= [];
        $this->messages[$domain] = array_replace($this->messages[$domain], $messages);
    }

    public function all(?string $domain = null): array
    {
        if (null !== $domain) {
            return ($this->messages[$domain.self::INTL_DOMAIN_SUFFIX] ?? []) + ($this->messages[$domain] ?? []);
        }
        $allMessages = [];
        foreach ($this->messages as $domain => $messages) {
            $allMessages[$domain] = ($allMessages[$domain] ?? []) + $messages;
        }
        return $allMessages;
    }
}

class CoalesceArrayPlus
{
    public function run()
    {
        $c = new CatalogueLike();
        $empty = $c->all('messages');
        $c->add(['a' => 'A']);
        return [$empty, $c->all('messages'), $c->all(), $c->all('other')];
    }
}
