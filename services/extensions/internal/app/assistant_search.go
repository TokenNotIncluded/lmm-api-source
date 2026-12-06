package app

import "errors"

func validateAssistantSearchConfiguration(cfg GoConfig) error {
	search := cfg.Assistant.Search
	switch search.Provider {
	case "", "none":
		if search.Endpoint != "" || search.APIKeyFile != "" || search.TimeoutMS != 0 {
			return errors.New("disabled assistant search cannot have provider settings")
		}
		return nil
	case "exa":
	default:
		return errors.New("assistant search provider must be exa or none")
	}
	if !cfg.Assistant.AgentRequired {
		return errors.New("assistant search requires the installed agent")
	}
	if !absolutePath(search.APIKeyFile) {
		return errors.New("assistant search requires an absolute private credential file")
	}
	if search.TimeoutMS < 0 || search.TimeoutMS > 30000 {
		return errors.New("assistant search timeout is out of bounds")
	}
	return nil
}
